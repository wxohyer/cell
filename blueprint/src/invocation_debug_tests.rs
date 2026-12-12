use super::*;
use crate::*;
fn request_granularity_call_fixture() -> (ProgramInvocation, FakeHost, DebugPause) {
    let (program, entry) = calls_fixture();
    let call = program
        .debug_sites()
        .into_iter()
        .find(|site| site.runtime_node == "call")
        .unwrap()
        .source;
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        entry,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        breakpoints: vec![call],
        granularity: DebugGranularity::Node,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost::default();
    let pause = debug_pause(&mut vm, &mut host);
    assert_eq!(pause.cursor.runtime_node, "call");
    assert_eq!(pause.cursor.phase, DebugPhase::BeforeNode);
    (vm, host, pause)
}

#[test]
fn breakpoint_clear_preserves_explicit_node_step_and_checkpoint_remains_selectable() {
    for granularity in [DebugGranularity::Node, DebugGranularity::Checkpoint] {
        let (mut vm, mut host, pause) = request_granularity_call_fixture();
        // The exact default policy installed when a source batch loses its last key.
        vm.set_debug_policy(Default::default()).unwrap();
        vm.debug_resume_with_granularity(pause.generation, DebugCommand::StepInto, granularity)
            .unwrap();
        let next = debug_pause(&mut vm, &mut host);
        if granularity == DebugGranularity::Node {
            assert_eq!(next.cursor.runtime_node, "child");
            assert_ne!(next.cursor.frame, pause.cursor.frame);
        } else {
            assert_eq!(next.cursor.runtime_node, "call");
            assert_eq!(next.cursor.ordinal, pause.cursor.ordinal);
            assert_eq!(next.cursor.phase, DebugPhase::BeforeEffect);
        }
    }
}

#[test]
fn breakpoint_rebind_during_cpu_slices_keeps_the_accepted_request_granularity() {
    for explicit in [false, true] {
        let (mut vm, mut host, pause) = request_granularity_call_fixture();
        if explicit {
            vm.debug_resume_with_granularity(
                pause.generation,
                DebugCommand::StepOver,
                DebugGranularity::Node,
            )
            .unwrap();
        } else {
            // The legacy entry point also captures the effective policy at acceptance.
            vm.debug_resume(pause.generation, DebugCommand::StepOver)
                .unwrap();
        }
        vm.step(&mut host, 1);
        assert!(
            vm.debug_pause().is_none(),
            "one instruction cannot finish the nested call"
        );
        let steps = vm.steps_used();
        vm.set_debug_policy(Default::default()).unwrap();
        assert_eq!(vm.steps_used(), steps);
        let next = debug_pause(&mut vm, &mut host);
        assert_eq!(next.cursor.runtime_node, "end");
        assert_eq!(next.cursor.frame, pause.cursor.frame);
        assert_eq!(next.cursor.phase, DebugPhase::BeforeNode);
    }
}

#[test]
fn breakpoint_request_granularity_does_not_stick_to_later_agent_requests() {
    let (program, entry) = calls_fixture();
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        entry,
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
    vm.debug_resume_with_granularity(
        begin.generation,
        DebugCommand::StepOver,
        DebugGranularity::Node,
    )
    .unwrap();
    let call = debug_pause(&mut vm, &mut host);
    assert_eq!(call.cursor.runtime_node, "call");
    // Failed requests cannot alter the paused lease or its future default mode.
    assert!(
        vm.debug_resume_with_granularity(
            call.generation + 1,
            DebugCommand::StepInto,
            DebugGranularity::Node
        )
        .is_err()
    );
    assert_eq!(vm.debug_pause(), Some(&call));
    vm.debug_resume(call.generation, DebugCommand::StepInto)
        .unwrap();
    let effect = debug_pause(&mut vm, &mut host);
    assert_eq!(effect.cursor.runtime_node, "call");
    assert_eq!(effect.cursor.phase, DebugPhase::BeforeEffect);
}

#[test]
fn breakpoint_explicit_checkpoint_overrides_node_default_for_only_one_request() {
    let (mut vm, mut host, call) = request_granularity_call_fixture();
    vm.debug_resume_with_granularity(
        call.generation,
        DebugCommand::StepInto,
        DebugGranularity::Checkpoint,
    )
    .unwrap();
    let effect = debug_pause(&mut vm, &mut host);
    assert_eq!(effect.cursor.phase, DebugPhase::BeforeEffect);
    // The unchanged Node policy still governs a subsequent legacy request.
    vm.debug_resume(effect.generation, DebugCommand::StepInto)
        .unwrap();
    let child = debug_pause(&mut vm, &mut host);
    assert_eq!(child.cursor.runtime_node, "child");
}

#[test]
fn deferred_delay_keeps_original_visit_in_wait_cursor_and_trace() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("seq", NodeKind::FlowControl(FlowControl::Sequence {
        outputs: vec!["out_0".into(), "out_1".into()],
    })));
    graph.add_node(Node::new("timer", NodeKind::Delay));
    graph.add_node(Node::new("sibling", NodeKind::ConsoleLog { prefix: None }));
    constant(&mut graph, "seconds", Value::Float(1.0));
    constant(&mut graph, "msg", Value::Str("ran".into()));
    graph.connect("seconds", "out", "timer", "duration").unwrap();
    graph.connect("msg", "out", "sibling", "in").unwrap();
    graph.connect_execution("seq", "out_0", "timer").unwrap();
    graph.connect_execution("seq", "out_1", "sibling").unwrap();
    let (mut program, entry) = program(graph, "seq", vec![]);
    mark_sources(&mut program);
    let mut vm = ProgramInvocation::new(
        Arc::new(program), entry, scope(), NamedValues::new(), ExecutionLimits::default(),
    ).unwrap();
    vm.set_debug_capture_policy(DebugCapturePolicy {
        trace_events: 64, trace_bytes: 16_384, ..Default::default()
    }).unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(complete(&mut vm, &mut host, 1), InvocationState::Suspended(Suspension::Delay(_))));
    vm.debug_request_pause().unwrap();
    let cursor = &vm.debug_pause().unwrap().cursor;
    assert_eq!(cursor.runtime_node, "timer");
    assert!(cursor.ordinal < host.messages[0].call.ordinal);
    let trace = vm.debug_trace(64, 16_384).unwrap();
    assert_eq!(trace.events.iter().filter(|e| e.cursor.runtime_node == "timer"
        && e.cursor.ordinal == cursor.ordinal && e.cursor.phase == DebugPhase::AfterEffect).count(), 1);
}

#[test]
fn timeline_wait_shares_sequence_delays_and_keeps_its_sample_site() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "seq",
        NodeKind::FlowControl(FlowControl::Sequence {
            outputs: vec!["out_0".into(), "out_1".into(), "out_2".into()],
        }),
    ));
    graph.add_node(Node::new(
        "timeline",
        NodeKind::Timeline(Arc::new(blueprint_definition::TimelineDefinition {
            length: 0.01,
            looping: true,
            ..Default::default()
        })),
    ));
    graph.add_node(Node::new("delay", NodeKind::Delay));
    constant(&mut graph, "seconds", Value::Float(0.005));
    graph
        .connect("seconds", "out", "delay", "duration")
        .unwrap();
    for (id, message) in [
        ("update", "sample"),
        ("sibling", "now"),
        ("delayed", "soon"),
    ] {
        graph.add_node(Node::new(id, NodeKind::ConsoleLog { prefix: None }));
        constant(&mut graph, message, Value::Str(message.into()));
        graph.connect(message, "out", id, "in").unwrap();
    }
    graph
        .connect_execution_pin("seq", "out_0", "timeline", "play_from_start")
        .unwrap();
    graph.connect_execution("seq", "out_1", "sibling").unwrap();
    graph.connect_execution("seq", "out_2", "delay").unwrap();
    graph
        .connect_execution("timeline", "update", "update")
        .unwrap();
    graph
        .connect_execution("delay", "completed", "delayed")
        .unwrap();

    let (mut program, entry) = program(graph, "seq", vec![]);
    mark_sources(&mut program);
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        entry,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    vm.set_debug_capture_policy(DebugCapturePolicy::editor())
        .unwrap();
    let mut host = FakeHost::default();
    let first_wait =
        InvocationState::Suspended(Suspension::Delay(std::time::Duration::from_millis(5)));
    assert_eq!(complete(&mut vm, &mut host, 1), first_wait);
    assert_eq!(
        host.messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["sample", "now"]
    );
    vm.resume(ResumePayload::DelayElapsed).unwrap();
    assert_eq!(complete(&mut vm, &mut host, 1), first_wait);
    assert_eq!(host.messages.last().unwrap().text, "soon");

    vm.debug_request_pause().unwrap();
    let pause = vm.debug_pause().unwrap().clone();
    assert_eq!(pause.cursor.runtime_node, "timeline");
    assert_eq!(vm.source_location(), Some(pause.cursor.source.clone()));
    assert!(pause.cursor.ordinal < host.messages[1].call.ordinal);
    let trace = vm.debug_trace(128, 32 * 1024).unwrap();
    assert_eq!(
        trace
            .events
            .iter()
            .filter(|e| e.cursor == pause.cursor)
            .count(),
        1
    );
    vm.debug_resume(pause.generation, DebugCommand::Continue)
        .unwrap();
    assert_eq!(vm.step(&mut host, 1).state, first_wait);
    vm.resume(ResumePayload::DelayElapsed).unwrap();
    assert_eq!(
        vm.frames.last().unwrap().effects["timeline"].values["track_0"],
        Value::Float(0.0),
    );
    assert_eq!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Suspended(Suspension::Delay(std::time::Duration::from_millis(10))),
    );
    assert_eq!(
        host.messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["sample", "now", "soon", "sample", "sample"]
    );
}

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
        InvocationState::DebugPaused(pause) => *pause,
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

#[test]
fn node_breakpoint_does_not_rehit_root_after_nested_dependency_breakpoint() {
    let mut graph = Graph::new();
    constant(&mut graph, "a", Value::Int(2));
    constant(&mut graph, "b", Value::Int(3));
    graph.add_node(Node::new("sum", NodeKind::Add));
    graph.connect("a", "out", "sum", "lhs").unwrap();
    graph.connect("b", "out", "sum", "rhs").unwrap();
    let (mut p, entry) = program(graph, "sum", vec![]);
    mark_sources(&mut p);
    let graph = p.entries[&entry].graph;
    let points = ["sum", "a"].map(|name| p.sources.nodes[&(graph, name.into())].clone());
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        entry,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        breakpoints: points.into(),
        granularity: DebugGranularity::Node,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost::default();
    for name in ["sum", "a"] {
        let pause = debug_pause(&mut vm, &mut host);
        assert_eq!(pause.reason, DebugPauseReason::Breakpoint);
        assert_eq!(pause.cursor.runtime_node, name);
        vm.debug_resume(pause.generation, DebugCommand::Continue)
            .unwrap();
    }
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
}

#[test]
fn node_step_over_skips_call_internals_and_step_into_uses_real_child_frame() {
    for command in [DebugCommand::StepOver, DebugCommand::StepInto] {
        let (p, entry) = calls_fixture();
        let mut vm = ProgramInvocation::new(
            Arc::new(p),
            entry,
            scope(),
            Default::default(),
            Default::default(),
        )
        .unwrap();
        vm.set_debug_policy(DebugPolicy {
            stop_on_entry: true,
            granularity: DebugGranularity::Node,
            ..Default::default()
        })
        .unwrap();
        let mut host = FakeHost::default();
        let begin = debug_pause(&mut vm, &mut host);
        vm.debug_resume(begin.generation, DebugCommand::StepOver)
            .unwrap();
        let call = debug_pause(&mut vm, &mut host);
        assert_eq!(call.cursor.runtime_node, "call");
        vm.debug_resume(call.generation, command).unwrap();
        let next = debug_pause(&mut vm, &mut host);
        if command == DebugCommand::StepOver {
            assert_eq!(next.cursor.runtime_node, "end");
            assert_eq!(next.cursor.frame, call.cursor.frame);
        } else {
            assert_eq!(next.cursor.runtime_node, "child");
            assert_ne!(next.cursor.frame, call.cursor.frame);
            vm.debug_resume(next.generation, DebugCommand::StepOut)
                .unwrap();
            let returned = debug_pause(&mut vm, &mut host);
            assert_eq!(returned.cursor.phase, DebugPhase::CallReturn);
            assert_eq!(returned.cursor.frame, call.cursor.frame);
        }
    }
}

#[test]
fn node_step_over_still_honors_breakpoints_inside_the_callee() {
    let (p, entry) = calls_fixture();
    let child = p
        .debug_sites()
        .into_iter()
        .find(|site| site.runtime_node == "child")
        .unwrap();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        entry,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        granularity: DebugGranularity::Node,
        breakpoints: vec![child.source],
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost::default();
    let begin = debug_pause(&mut vm, &mut host);
    vm.debug_resume(begin.generation, DebugCommand::StepOver)
        .unwrap();
    let call = debug_pause(&mut vm, &mut host);
    vm.debug_resume(call.generation, DebugCommand::StepOver)
        .unwrap();
    let child = debug_pause(&mut vm, &mut host);
    assert_eq!(child.reason, DebugPauseReason::Breakpoint);
    assert_eq!(child.cursor.runtime_node, "child");
}

#[test]
fn debug_site_catalog_rejects_missing_generated_parameter_and_foreign_versions() {
    let (mut p, entry) = calls_fixture();
    let g = p.entries[&entry].graph;
    let point = p.sources.nodes[&(g, "begin".into())].clone();
    let exact = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: p.owner.project,
            resource: p.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [1; 32],
            },
        },
        definition: p.owner.definition,
    };
    p.definition_source = Some(exact);
    let good = DebugPolicy {
        breakpoints: vec![point.clone()],
        source: Some(exact),
        ..Default::default()
    };
    p.validate_debug_policy(&good).unwrap();
    assert!(
        p.debug_sites()
            .iter()
            .all(|site| site.definition_source == Some(exact))
    );
    let mut bad = good.clone();
    bad.source.as_mut().unwrap().resource.version = ResourceVersion::Author {
        project_revision: 1,
        document_revision: 2,
        fingerprint: [2; 32],
    };
    assert!(p.validate_debug_policy(&bad).is_err());
    let mut missing = good.clone();
    missing.breakpoints[0].node = Some(cell_id::SystemIdGenerator.generate());
    assert!(p.validate_debug_policy(&missing).is_err());
    let mut duplicate = good.clone();
    duplicate.breakpoints.push(point.clone());
    assert!(p.validate_debug_policy(&duplicate).is_err());
    for kind in [
        DebugSourceKind::GeneratedDefault,
        DebugSourceKind::ParameterBinding,
        DebugSourceKind::ImportedProjection,
    ] {
        p.sources.debug_sources.insert((g, "begin".into()), kind);
        assert!(p.validate_debug_policy(&good).is_err());
        assert!(!p.debug_sites().iter().any(|site| site.source == point));
    }
}

#[test]
fn loop_body_breakpoint_hits_each_new_visit_without_resetting_budget() {
    let mut graph = Graph::new();
    constant(&mut graph, "count", Value::Int(3));
    constant(&mut graph, "body", Value::Int(7));
    graph.add_node(Node::new("loop", NodeKind::Loop));
    graph.connect("count", "out", "loop", "count").unwrap();
    graph.connect("body", "out", "loop", "body").unwrap();
    let (mut p, entry) = program(graph, "loop", vec![]);
    mark_sources(&mut p);
    let source = p.sources.nodes[&(p.entries[&entry].graph, "body".into())].clone();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        entry,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        breakpoints: vec![source],
        granularity: DebugGranularity::Node,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost::default();
    let mut previous = 0;
    let mut steps = 0;
    for _ in 0..3 {
        let pause = debug_pause(&mut vm, &mut host);
        assert_eq!(pause.cursor.runtime_node, "body");
        assert!(pause.cursor.ordinal > previous);
        assert!(vm.steps_used() > steps);
        previous = pause.cursor.ordinal;
        steps = vm.steps_used();
        vm.debug_resume(pause.generation, DebugCommand::Continue)
            .unwrap();
    }
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
}

#[test]
fn node_step_over_wait_preserves_delay_until_host_resume() {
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
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        granularity: DebugGranularity::Node,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost::default();
    let begin = debug_pause(&mut vm, &mut host);
    vm.debug_resume(begin.generation, DebugCommand::StepOver)
        .unwrap();
    let delay = debug_pause(&mut vm, &mut host);
    assert_eq!(delay.cursor.runtime_node, "delay");
    vm.debug_resume(delay.generation, DebugCommand::StepOver)
        .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Suspended(Suspension::Delay(_))
    ));
    let steps = vm.steps_used();
    let pause = vm.debug_pause().unwrap().clone();
    vm.debug_snapshot(pause.generation, Default::default())
        .unwrap();
    assert_eq!(vm.step(&mut host, 1).steps_consumed, 0);
    assert_eq!(vm.steps_used(), steps);
    vm.debug_resume(pause.generation, DebugCommand::Continue)
        .unwrap();
    vm.resume(ResumePayload::DelayElapsed).unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
}

#[test]
fn debug_policy_capacity_is_budgeted_without_recharging_toggles() {
    let (p, key) = calls_fixture();
    let source = p.debug_sites()[0].source.clone();
    let policy = DebugPolicy {
        breakpoints: vec![source],
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(p.clone()),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let before = vm.retained_bytes();
    vm.set_debug_policy(policy.clone()).unwrap();
    let charged = vm.retained_bytes();
    assert!(charged > before);
    for _ in 0..20 {
        vm.set_debug_policy(Default::default()).unwrap();
        vm.set_debug_policy(policy.clone()).unwrap();
        assert_eq!(vm.retained_bytes(), charged);
    }
    let private_base = before;
    assert!(
        ProgramInvocation::new(
            Arc::new(p.clone()),
            key,
            scope(),
            Default::default(),
            ExecutionLimits {
                retained_bytes: 1,
                ..Default::default()
            },
        )
        .is_err()
    );
    // Keep the original one-byte debug increment after explicit control fees.
    let mut limited = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        ExecutionLimits {
            retained_bytes: private_base + 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(limited.retained_bytes(), private_base);
    let before = limited.retained_bytes();
    assert!(limited.set_debug_policy(policy).is_err());
    assert_eq!(limited.retained_bytes(), before);
    assert!(limited.debug_pause().is_none());
}
