use super::*;
use blueprint_definition::FunctionPurity;

fn pure_fixture() -> (CompiledProgram, EntryKey, PortId) {
    let mut ids = cell_id::SystemIdGenerator;
    let export = ids.generate();
    let left: PortId = ids.generate();
    let right: PortId = ids.generate();
    let result: PortId = ids.generate();
    let mut body = Graph::new();
    body.add_node(Node::new("start", NodeKind::BeginPlay));
    body.add_node(Node::new("branch", NodeKind::Branch));
    constant(&mut body, "condition", Value::Bool(true));
    body.connect("condition", "out", "branch", "condition")
        .unwrap();
    let spec = double_spec(HostOperation::UiGetValue);
    body.add_node(Node::new(
        "query",
        NodeKind::HostQuery {
            operation: spec.operation,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]),
        },
    ));
    body.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([
                (left.to_string(), ValueType::Int),
                (right.to_string(), ValueType::Int),
            ]),
        },
    ));
    body.connect("query", "left", "return", &left.to_string())
        .unwrap();
    body.connect("query", "right", "return", &right.to_string())
        .unwrap();
    body.connect_execution("start", "then", "branch").unwrap();
    for pin in ["true", "false"] {
        body.connect_execution("branch", pin, "return").unwrap();
    }
    let call = NodeKind::CallFunction {
        export,
        purity: FunctionPurity::Pure,
        inputs: BTreeMap::new(),
        outputs: BTreeMap::from([
            (left.to_string(), ValueType::Int),
            (right.to_string(), ValueType::Int),
        ]),
    };
    assert!(!call.is_effect());
    let mut parent = Graph::new();
    parent.add_node(Node::new("start", NodeKind::BeginPlay));
    parent.add_node(Node::new("call", call.clone()));
    parent.add_node(Node::new("unused", call));
    constant(&mut parent, "ten", Value::Int(10));
    parent.add_node(Node::new("mul", NodeKind::Mul));
    parent
        .connect("call", &right.to_string(), "mul", "lhs")
        .unwrap();
    parent.connect("ten", "out", "mul", "rhs").unwrap();
    parent.add_node(Node::new("sum", NodeKind::Add));
    parent.connect("mul", "prod", "sum", "lhs").unwrap();
    parent
        .connect("call", &left.to_string(), "sum", "rhs")
        .unwrap();
    parent.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Int)]),
        },
    ));
    parent
        .connect("sum", "sum", "return", &result.to_string())
        .unwrap();
    parent.connect_execution("start", "then", "return").unwrap();
    let (mut program, key) = program(
        parent,
        "start",
        vec![EntryPort {
            id: result,
            name: "result".into(),
            ty: ValueType::Int,
        }],
    );
    let graph = ids.generate();
    program.graphs.insert(graph, Arc::new(body));
    program.entries.insert(
        EntryKey::Function(export),
        CompiledEntry {
            graph,
            node: "start".into(),
            inputs: vec![],
            outputs: vec![
                EntryPort {
                    id: left,
                    name: "left".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: right,
                    name: "right".into(),
                    ty: ValueType::Int,
                },
            ],
        },
    );
    program
        .function_purities
        .insert(export, FunctionPurity::Pure);
    program.required_specs.push(spec);
    (program, key, result)
}

#[test]
fn data_demand_preserves_branch_return_requested_pin_and_sibling_outputs_once() {
    for slice in [1, 1000] {
        let (program, key, result) = pure_fixture();
        let mut host = FakeHost {
            specs: program.required_specs.clone(),
            ..Default::default()
        };
        let mut vm = ProgramInvocation::new(
            Arc::new(program),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        assert_eq!(
            complete(&mut vm, &mut host, slice),
            InvocationState::Completed(BTreeMap::from([(result, Value::Int(21))]))
        );
        assert_eq!(
            host.queries, 1,
            "both outputs must share one call; unused call must not run"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn data_demand_return_budget_failure_preserves_callee_fault_context() {
    let (mut program, key, _) = pure_fixture();
    let export = *program.function_purities.keys().next().unwrap();
    let child = program.entries[&EntryKey::Function(export)].graph;
    let source = SourceLocation {
        owner: program.owner,
        graph: child,
        node: Some(cell_id::SystemIdGenerator.generate()),
        pin: None,
        port: None,
    };
    program
        .sources
        .nodes
        .insert((child, "return".into()), source.clone());
    let host = || FakeHost {
        specs: program.required_specs.clone(),
        ..Default::default()
    };
    let mut reference_host = host();
    let mut limited_host = host();
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();
    let policy = crate::DebugCapturePolicy::editor();
    let start = |retained_bytes| {
        let mut vm = ProgramInvocation::new_prepared(
            prepared.clone(),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits {
                retained_bytes,
                ..Default::default()
            },
        )
        .unwrap();
        vm.set_debug_capture_policy(policy.clone()).unwrap();
        vm
    };
    let mut reference = start(ExecutionLimits::default().retained_bytes);
    let return_step = (0..128)
        .find(|_| {
            let before = reference.frames.len();
            reference.step(&mut reference_host, 1);
            before == 2 && reference.frames.len() == 1
        })
        .expect("reference completes the callee return");

    let mut limited = start(reference.retained_bytes() - 1);
    let state = limited.step(&mut limited_host, return_step + 1).state;
    let InvocationState::Faulted(message) = state else {
        panic!("expected a return-budget fault, got {state:?}");
    };
    assert_eq!(message, "execution retained data budget exhausted");
    let fault = limited
        .debug_failure_snapshot(&message, policy.fault_limits)
        .unwrap();
    assert_eq!(fault.source, Some(source.clone()));
    assert_eq!(fault.frames.len(), 2);
    assert_eq!(fault.frames[0].source, Some(source));
    assert_eq!(
        limited
            .frames
            .last()
            .unwrap()
            .eval
            .last()
            .unwrap()
            .inputs
            .len(),
        2
    );
}

#[test]
fn pure_runtime_contract_rejects_external_effects_suspension_and_impure_callees() {
    for bad in [
        NodeKind::PrintString,
        NodeKind::SetVariable {
            variable: cell_id::SystemIdGenerator.generate(),
            ty: ValueType::Int,
        },
        NodeKind::Delay,
    ] {
        let (mut program, _, _) = pure_fixture();
        let id = *program.function_purities.keys().next().unwrap();
        let graph = program.entries[&EntryKey::Function(id)].graph;
        Arc::make_mut(program.graphs.get_mut(&graph).unwrap()).add_node(Node::new("bad", bad));
        assert!(
            program
                .validate()
                .unwrap_err()
                .contains("external effect or suspension")
        );
    }
    let (mut program, _, _) = pure_fixture();
    let id = *program.function_purities.keys().next().unwrap();
    let graph = program.entries[&EntryKey::Function(id)].graph;
    Arc::make_mut(program.graphs.get_mut(&graph).unwrap()).add_node(Node::new(
        "bad",
        NodeKind::CallFunction {
            export: cell_id::SystemIdGenerator.generate(),
            purity: FunctionPurity::Impure,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        },
    ));
    assert!(program.validate().unwrap_err().contains("impure function"));
}

#[test]
fn epoch_change_discards_an_inflight_pure_call_and_restarts_its_demand() {
    let (program, key, result) = pure_fixture();
    let mut host = FakeHost {
        specs: program.required_specs.clone(),
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    for _ in 0..1000 {
        vm.step(&mut host, 1);
        if host.queries == 1 {
            break;
        }
    }
    assert_eq!(host.queries, 1);
    host.epoch += 1;
    assert_eq!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(BTreeMap::from([(result, Value::Int(21))]))
    );
    assert_eq!(
        host.queries, 2,
        "inflight state read must be refreshed after an epoch change"
    );
}

#[test]
fn pure_call_uses_shared_total_steps_and_cancellation_budget() {
    let (program, key, _) = pure_fixture();
    let mut host = FakeHost {
        specs: program.required_specs.clone(),
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits {
            steps: 5,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Faulted(_)
    ));
    assert_eq!(vm.steps_used(), 5);
    let (program, key, _) = pure_fixture();
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    vm.step(&mut host, 1);
    vm.cancel(&mut host);
    assert_eq!(vm.step(&mut host, 1).state, InvocationState::Cancelled);
}

#[test]
fn state_reads_are_cached_only_for_one_flow_demand() {
    let (mut program, key, result) = pure_fixture();
    let graph = program.entries[&key].graph;
    let parent = Arc::make_mut(program.graphs.get_mut(&graph).unwrap());
    parent.add_node(Node::new("log", NodeKind::ConsoleLog { prefix: None }));
    parent.connect("sum", "sum", "log", "in").unwrap();
    parent.connect_execution("start", "then", "log").unwrap();
    parent.connect_execution("log", "then", "return").unwrap();
    let mut host = FakeHost {
        specs: program.required_specs.clone(),
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert_eq!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(BTreeMap::from([(result, Value::Int(21))]))
    );
    assert_eq!(host.queries, 2);
    assert_eq!(host.messages.len(), 1);
}

#[test]
fn a_pure_call_as_data_entry_retains_every_declared_output() {
    let (mut program, key, _) = pure_fixture();
    let export = *program.function_purities.keys().next().unwrap();
    let ports = program.entries[&EntryKey::Function(export)].outputs.clone();
    let entry = program.entries.get_mut(&key).unwrap();
    entry.node = "call".into();
    entry.outputs = ports.clone();
    let mut host = FakeHost {
        specs: program.required_specs.clone(),
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert_eq!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(BTreeMap::from([
            (ports[0].id, Value::Int(1)),
            (ports[1].id, Value::Int(2))
        ]))
    );
    assert_eq!(host.queries, 1);
}

#[test]
fn pure_function_can_mutate_lexical_locals_without_writing_external_state() {
    let (mut program, key, result) = pure_fixture();
    let export = *program.function_purities.keys().next().unwrap();
    let entry = &program.entries[&EntryKey::Function(export)];
    let graph = entry.graph;
    let left = entry.outputs[0].id;
    let local = cell_id::SystemIdGenerator.generate();
    program.locals.insert(
        graph,
        BTreeMap::from([(
            local,
            crate::CompiledLocalVariable {
                id: local,
                name: "scratch".into(),
                data_type: ValueType::Int,
                default: Value::Int(0),
            },
        )]),
    );
    let body = Arc::make_mut(program.graphs.get_mut(&graph).unwrap());
    constant(body, "six", Value::Int(6));
    body.add_node(Node::new(
        "set",
        NodeKind::SetLocal {
            variable: local,
            ty: ValueType::Int,
        },
    ));
    body.add_node(Node::new(
        "get",
        NodeKind::GetLocal {
            variable: local,
            ty: ValueType::Int,
        },
    ));
    body.connect("six", "out", "set", "value").unwrap();
    body.connect("get", "out", "return", &left.to_string())
        .unwrap();
    body.connect_execution("start", "then", "set").unwrap();
    body.connect_execution("set", "then", "branch").unwrap();
    let mut host = FakeHost {
        specs: program.required_specs.clone(),
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert_eq!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(BTreeMap::from([(result, Value::Int(26))]))
    );
    assert_eq!(host.epoch, 0);
    assert_eq!(host.commands, 0);
}

#[test]
fn epoch_change_refreshes_captured_arguments_even_when_pure_call_is_the_data_entry() {
    let (mut program, key, _) = pure_fixture();
    let export = *program.function_purities.keys().next().unwrap();
    let variable = cell_id::SystemIdGenerator.generate();
    let argument = cell_id::SystemIdGenerator.generate();
    let entry = program
        .entries
        .get_mut(&EntryKey::Function(export))
        .unwrap();
    let child_graph = entry.graph;
    let ports = entry.outputs.clone();
    entry.inputs.push(EntryPort {
        id: argument,
        name: "argument".into(),
        ty: ValueType::Int,
    });
    let body = Arc::make_mut(program.graphs.get_mut(&child_graph).unwrap());
    body.add_node(Node::new(
        "argument",
        NodeKind::Input {
            name: argument.to_string(),
            ty: ValueType::Int,
        },
    ));
    body.connect("argument", "out", "return", &ports[0].id.to_string())
        .unwrap();
    let root = program.entries.get_mut(&key).unwrap();
    root.node = "call".into();
    root.outputs = ports.clone();
    let graph = root.graph;
    let parent = Arc::make_mut(program.graphs.get_mut(&graph).unwrap());
    parent.add_node(Node::new(
        "variable",
        NodeKind::GetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    for id in ["call", "unused"] {
        let node = parent.nodes.get_mut(id).unwrap();
        if let NodeKind::CallFunction { inputs, .. } = &mut node.kind {
            inputs.insert(argument.to_string(), ValueType::Int);
        }
        node.input_types
            .insert(argument.to_string(), ValueType::Int);
    }
    parent
        .connect("variable", "out", "call", &argument.to_string())
        .unwrap();
    program
        .variables
        .insert(variable, (ValueType::Int, Value::Int(1)));
    let mut host = FakeHost {
        specs: program.required_specs.clone(),
        variables: HashMap::from([(variable, Value::Int(1))]),
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    for _ in 0..1000 {
        vm.step(&mut host, 1);
        if host.queries == 1 {
            break;
        }
    }
    assert_eq!(host.queries, 1);
    host.variables.insert(variable, Value::Int(9));
    host.epoch += 1;
    assert_eq!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(BTreeMap::from([
            (ports[0].id, Value::Int(9)),
            (ports[1].id, Value::Int(2)),
        ]))
    );
    assert_eq!(host.queries, 2);
}
