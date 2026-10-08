use super::*;
use crate::*;
fn mark_sources(program: &mut CompiledProgram) {
    let mut ids = cell_id::SystemIdGenerator;
    for (graph_id, graph) in &program.graphs {
        for node in graph.nodes.values() {
            program.sources.nodes.insert(
                (*graph_id, node.id.clone()),
                SourceLocation {
                    owner: program.owner,
                    graph: *graph_id,
                    node: Some(ids.generate()),
                    pin: None,
                    port: None,
                },
            );
            program
                .sources
                .debug_sources
                .insert((*graph_id, node.id.clone()), DebugSourceKind::Authored);
        }
    }
}
fn debug_pause(vm: &mut ProgramInvocation, host: &mut dyn Host) -> DebugPause {
    match complete(vm, host, 1) {
        InvocationState::DebugPaused(pause) => pause,
        state => panic!("expected pause, got {state:?}"),
    }
}
#[test]
fn debug_before_after_effect_never_replays_and_snapshot_does_not_evaluate() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "host",
        NodeKind::HostCommand {
            operation: HostOperation::UiSetText,
            inputs: Default::default(),
            outputs: BTreeMap::from([
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]),
        },
    ));
    graph.connect_execution("begin", "then", "host").unwrap();
    let (mut p, key) = program(graph, "begin", vec![]);
    p.required_specs.push(double_spec(HostOperation::UiSetText));
    mark_sources(&mut p);
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost {
        specs: vec![double_spec(HostOperation::UiSetText)],
        ..Default::default()
    };
    let begin = debug_pause(&mut vm, &mut host);
    assert_eq!(begin.cursor.runtime_node, "begin");
    vm.debug_resume(begin.generation, DebugCommand::StepOver)
        .unwrap();
    let before = debug_pause(&mut vm, &mut host);
    assert_eq!(before.cursor.runtime_node, "host");
    assert_eq!(host.commands, 0);
    vm.debug_resume(before.generation, DebugCommand::StepOver)
        .unwrap();
    let after = debug_pause(&mut vm, &mut host);
    assert_eq!(after.cursor.phase, DebugPhase::AfterEffect);
    assert_eq!(host.commands, 1);
    let steps = vm.steps_used();
    let bytes = vm.retained_bytes();
    let snapshot = vm
        .debug_snapshot(after.generation, Default::default())
        .unwrap();
    assert_eq!(snapshot.frames.len(), 1);
    assert!(
        snapshot.frames[0]
            .temporaries
            .iter()
            .any(|value| value.name == "output.left" && value.value == Some(Value::Int(1)))
    );
    assert_eq!(vm.steps_used(), steps);
    assert_eq!(vm.retained_bytes(), bytes);
    assert_eq!(host.queries, 0);
    vm.set_debug_policy(Default::default()).unwrap();
    assert_eq!(vm.debug_pause().unwrap().generation, after.generation);
    vm.debug_resume(after.generation, DebugCommand::Continue)
        .unwrap();
    assert!(
        vm.debug_resume(after.generation, DebugCommand::Continue)
            .is_err()
    );
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.commands, 1);
    assert!(
        vm.debug_snapshot(after.generation, Default::default())
            .is_err()
    );
}
#[test]
fn generated_default_is_not_an_authored_step_or_breakpoint() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    constant(&mut graph, "default", Value::Int(1));
    graph.add_node(Node::new(
        "host",
        NodeKind::HostCommand {
            operation: HostOperation::UiSetText,
            inputs: BTreeMap::from([("value".into(), ValueType::Int)]),
            outputs: Default::default(),
        },
    ));
    graph.connect("default", "out", "host", "value").unwrap();
    graph.connect_execution("begin", "then", "host").unwrap();
    let (mut p, key) = program(graph, "begin", vec![]);
    let spec = HostOperationSpec {
        operation: HostOperation::UiSetText,
        version: 1,
        kind: HostOperationKind::Command,
        inputs: vec![HostParameter {
            name: "value".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
        outputs: vec![],
    };
    p.required_specs.push(spec.clone());
    mark_sources(&mut p);
    let g = p.entries[&key].graph;
    p.sources
        .debug_sources
        .insert((g, "default".into()), DebugSourceKind::GeneratedDefault);
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost {
        specs: vec![spec],
        ..Default::default()
    };
    for _ in 0..3 {
        let pause = debug_pause(&mut vm, &mut host);
        assert_ne!(pause.cursor.runtime_node, "default");
        vm.debug_resume(pause.generation, DebugCommand::StepInto)
            .unwrap();
    }
    assert_eq!(host.commands, 0);
}
fn calls_fixture() -> (CompiledProgram, EntryKey) {
    let mut ids = cell_id::SystemIdGenerator;
    let export = ids.generate();
    let port: PortId = ids.generate();
    let mut root = Graph::new();
    root.add_node(Node::new("begin", NodeKind::BeginPlay));
    root.add_node(Node::new(
        "call",
        NodeKind::CallFunction {
            purity: Default::default(),
            export,
            inputs: Default::default(),
            outputs: BTreeMap::from([(port.to_string(), ValueType::Int)]),
        },
    ));
    root.add_node(Node::new("end", NodeKind::BeginPlay));
    root.connect_execution("begin", "then", "call").unwrap();
    // End needs an execution input, using a no-output Return.
    root.nodes.get_mut("end").unwrap().kind = NodeKind::Return {
        outputs: Default::default(),
    };
    root.connect_execution("call", "then", "end").unwrap();
    let (mut p, key) = program(root, "begin", vec![]);
    let graph = ids.generate();
    let mut child = Graph::new();
    child.add_node(Node::new("child", NodeKind::BeginPlay));
    constant(&mut child, "value", Value::Int(7));
    child.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(port.to_string(), ValueType::Int)]),
        },
    ));
    child.connect_execution("child", "then", "return").unwrap();
    child
        .connect("value", "out", "return", &port.to_string())
        .unwrap();
    p.graphs.insert(graph, Arc::new(child));
    p.entries.insert(
        EntryKey::Function(export),
        CompiledEntry {
            graph,
            node: "child".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: port,
                name: "result".into(),
                ty: ValueType::Int,
            }],
        },
    );
    mark_sources(&mut p);
    (p, key)
}
#[test]
fn step_into_over_out_uses_real_frames_not_cpu_slices() {
    let (p, key) = calls_fixture();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost::default();
    let begin = debug_pause(&mut vm, &mut host);
    vm.debug_resume(begin.generation, DebugCommand::StepOver)
        .unwrap();
    let call = debug_pause(&mut vm, &mut host);
    assert_eq!(call.cursor.runtime_node, "call");
    vm.debug_resume(call.generation, DebugCommand::StepInto)
        .unwrap();
    let call_effect = debug_pause(&mut vm, &mut host);
    assert_eq!(call_effect.cursor.phase, DebugPhase::BeforeEffect);
    vm.debug_resume(call_effect.generation, DebugCommand::StepInto)
        .unwrap();
    let child = debug_pause(&mut vm, &mut host);
    assert_eq!(child.cursor.runtime_node, "child");
    assert_eq!(
        vm.debug_snapshot(child.generation, Default::default())
            .unwrap()
            .frames
            .len(),
        2
    );
    vm.debug_resume(child.generation, DebugCommand::StepOut)
        .unwrap();
    let returned = debug_pause(&mut vm, &mut host);
    assert_eq!(returned.cursor.phase, DebugPhase::CallReturn);
    assert_eq!(
        vm.debug_snapshot(returned.generation, Default::default())
            .unwrap()
            .frames
            .len(),
        1
    );
    vm.debug_resume(returned.generation, DebugCommand::Continue)
        .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
}
#[test]
fn suspended_debug_snapshot_keeps_original_wait_and_cancellation() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    constant(&mut graph, "duration", Value::Float(2.));
    graph.add_node(Node::new("delay", NodeKind::Delay));
    graph.connect_execution("begin", "then", "delay").unwrap();
    graph
        .connect("duration", "out", "delay", "duration")
        .unwrap();
    let (mut p, key) = program(graph, "begin", vec![]);
    mark_sources(&mut p);
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Suspended(Suspension::Delay(_))
    ));
    let steps = vm.steps_used();
    vm.debug_request_pause().unwrap();
    let pause = vm.debug_pause().unwrap().clone();
    assert_eq!(
        vm.debug_snapshot(pause.generation, Default::default())
            .unwrap()
            .frames
            .len(),
        1
    );
    assert!(matches!(vm.state(), InvocationState::Suspended(_)));
    vm.debug_resume(pause.generation, DebugCommand::StepInto)
        .unwrap();
    assert!(matches!(vm.state(), InvocationState::Suspended(_)));
    assert_eq!(vm.step(&mut host, 1).steps_consumed, 0);
    vm.resume(ResumePayload::DelayElapsed).unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert!(vm.steps_used() > steps);
}

#[test]
fn structural_debug_effect_requires_exact_ack_and_never_reexecutes_after_install() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "host",
        NodeKind::HostCommand {
            operation: HostOperation::UiSetText,
            inputs: Default::default(),
            outputs: BTreeMap::from([
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]),
        },
    ));
    graph.connect_execution("begin", "then", "host").unwrap();
    let (mut p, key) = program(graph, "begin", vec![]);
    p.required_specs.push(double_spec(HostOperation::UiSetText));
    mark_sources(&mut p);
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost {
        specs: vec![double_spec(HostOperation::UiSetText)],
        install_after_command: true,
        boundary_after_command: true,
        ..Default::default()
    };
    let begin = debug_pause(&mut vm, &mut host);
    vm.debug_resume(begin.generation, DebugCommand::StepOver)
        .unwrap();
    let before = debug_pause(&mut vm, &mut host);
    assert_eq!(host.commands, 0);
    vm.debug_resume(before.generation, DebugCommand::StepOver)
        .unwrap();
    let pause = debug_pause(&mut vm, &mut host);
    assert_eq!(pause.cursor.phase, DebugPhase::AwaitInstall);
    assert_eq!(host.commands, 1);
    let identity = vm.debug_install_identity().unwrap().clone();
    let mut foreign = identity.clone();
    foreign.call.ordinal += 1;
    assert!(vm.debug_ack_install(&foreign).is_err());
    assert!(
        vm.debug_resume(pause.generation, DebugCommand::StepInto)
            .is_err()
    );
    assert_eq!(vm.debug_pause().unwrap().generation, pause.generation);
    vm.debug_ack_install(&identity).unwrap();
    assert!(vm.debug_ack_install(&identity).is_err());
    vm.debug_resume(pause.generation, DebugCommand::Continue)
        .unwrap();
    host.safe_point = false;
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.commands, 1);
}

#[test]
fn debug_snapshot_row_and_byte_limits_are_real_bounds() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    let (mut p, key) = program(graph, "begin", vec![]);
    let mut args = NamedValues::new();
    for index in 0..32 {
        let id = cell_id::SystemIdGenerator.generate();
        p.entries.get_mut(&key).unwrap().inputs.push(EntryPort {
            id,
            name: format!("value{index}"),
            ty: ValueType::Str,
        });
        args.insert(id, Value::Str("x".repeat(1024)));
    }
    mark_sources(&mut p);
    let mut vm =
        ProgramInvocation::new(Arc::new(p), key, scope(), args, Default::default()).unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let pause = debug_pause(&mut vm, &mut FakeHost::default());
    let snapshot = vm
        .debug_snapshot(
            pause.generation,
            DebugSnapshotLimits {
                frames: 1,
                values: 2,
                bytes: 4096,
            },
        )
        .unwrap();
    assert!(snapshot.truncated);
    assert!(snapshot.frames[0].arguments.len() <= 2);
    assert!(
        vm.debug_snapshot(
            pause.generation,
            DebugSnapshotLimits {
                bytes: 1,
                ..Default::default()
            }
        )
        .is_err()
    );
}
