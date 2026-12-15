//! 从实际执行连线运行流程节点，按日志顺序验证输出和恢复。
use super::*;
use crate::FlowControl;

fn flow(graph: &mut Graph, id: &str, kind: FlowControl) {
    graph.add_node(Node::new(id, NodeKind::FlowControl(kind)));
}

fn outputs(count: usize) -> Vec<String> {
    (0..count).map(|i| format!("out_{i}")).collect()
}

fn log_node(graph: &mut Graph, id: &str, message: &str) {
    let value = format!("{id}_text");
    constant(graph, &value, Value::Str(message.to_owned()));
    graph.add_node(Node::new(id, NodeKind::ConsoleLog { prefix: None }));
    graph.connect(&value, "out", id, "in").unwrap();
}

fn sequence(graph: &mut Graph, id: &str, destinations: &[(&str, &str)]) {
    flow(graph, id, FlowControl::Sequence { outputs: outputs(destinations.len()) });
    for (i, (target, pin)) in destinations.iter().enumerate() {
        graph.connect_execution_pin(id, &format!("out_{i}"), target, pin).unwrap();
    }
}

fn vm(graph: Graph, entry: &str) -> ProgramInvocation {
    let (program, key) = program(graph, entry, vec![]);
    ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap()
}

fn messages(host: &FakeHost) -> Vec<&str> {
    host.messages.iter().map(|message| message.text.as_str()).collect()
}

#[test]
fn switch_routes_by_value_and_preserves_dynamic_output_order() {
    let mut graph = Graph::new();
    for text in ["match", "miss", "wrong"] {
        log_node(&mut graph, text, text);
    }
    flow(&mut graph, "int", FlowControl::SwitchOnInt {
        start_index: -1, has_default: true, cases: vec!["case_7".into(), "case_2".into()],
    });
    flow(&mut graph, "string", FlowControl::SwitchOnString {
        has_default: true,
        case_sensitive: false,
        cases: vec![("case_7".into(), "unused".into())],
    });
    graph.connect_execution("int", "case_2", "match").unwrap();
    graph.connect_execution("int", "case_7", "wrong").unwrap();
    graph.connect_execution("string", "case_7", "wrong").unwrap();
    graph.connect_execution("string", "default", "miss").unwrap();
    sequence(&mut graph, "seq", &[("int", "exec"), ("string", "exec")]);
    let mut host = FakeHost::default();
    assert!(matches!(complete(&mut vm(graph, "seq"), &mut host, 1), InvocationState::Completed(_)));
    assert_eq!(messages(&host), ["match", "miss"]);
}

#[test]
fn switch_on_string_honors_case_sensitivity_flag() {
    let mut graph = Graph::new();
    constant(&mut graph, "input", Value::Str("Start".into()));
    for text in ["insensitive_hit", "sensitive_default", "wrong"] {
        log_node(&mut graph, text, text);
    }
    flow(&mut graph, "insensitive", FlowControl::SwitchOnString {
        has_default: true,
        case_sensitive: false,
        cases: vec![("case_0".into(), "start".into())],
    });
    flow(&mut graph, "sensitive", FlowControl::SwitchOnString {
        has_default: true,
        case_sensitive: true,
        cases: vec![("case_0".into(), "start".into())],
    });
    graph.connect("input", "out", "insensitive", "selection").unwrap();
    graph.connect("input", "out", "sensitive", "selection").unwrap();
    graph.connect_execution("insensitive", "case_0", "insensitive_hit").unwrap();
    graph.connect_execution("insensitive", "default", "wrong").unwrap();
    graph.connect_execution("sensitive", "case_0", "wrong").unwrap();
    graph.connect_execution("sensitive", "default", "sensitive_default").unwrap();
    sequence(&mut graph, "seq", &[("insensitive", "exec"), ("sensitive", "exec")]);
    let mut host = FakeHost::default();
    assert!(matches!(complete(&mut vm(graph, "seq"), &mut host, 1), InvocationState::Completed(_)));
    assert_eq!(messages(&host), ["insensitive_hit", "sensitive_default"]);
}

#[test]
fn stateful_nodes_distinguish_control_inputs_from_execution() {
    let mut graph = Graph::new();
    for text in ["once", "n", "a", "b", "gate", "first", "second"] {
        log_node(&mut graph, text, text);
    }
    for (id, kind, pin, log) in [
        ("one", FlowControl::DoOnce, "completed", "once"),
        ("count", FlowControl::DoN, "exit", "n"),
        ("flip", FlowControl::FlipFlop, "a", "a"),
        ("door", FlowControl::Gate, "exit", "gate"),
        ("multi", FlowControl::MultiGate { outputs: outputs(2) }, "out_0", "first"),
    ] {
        flow(&mut graph, id, kind);
        graph.connect_execution(id, pin, log).unwrap();
    }
    graph.connect_execution("flip", "b", "b").unwrap();
    graph.connect_execution("multi", "out_1", "second").unwrap();
    sequence(&mut graph, "seq", &[
        ("one", "exec"), ("one", "exec"), ("one", "reset"), ("one", "exec"),
        ("count", "exec"), ("count", "exec"), ("count", "reset"), ("count", "exec"),
        ("flip", "exec"), ("flip", "exec"), ("flip", "exec"),
        ("door", "exec"), ("door", "open"), ("door", "exec"), ("door", "close"), ("door", "exec"),
        ("door", "toggle"), ("door", "exec"),
        ("multi", "exec"), ("multi", "exec"), ("multi", "exec"), ("multi", "reset"), ("multi", "exec"),
    ]);
    let mut host = FakeHost::default();
    assert!(matches!(complete(&mut vm(graph, "seq"), &mut host, 1), InvocationState::Completed(_)));
    assert_eq!(
        messages(&host),
        ["once", "once", "n", "n", "a", "b", "a", "gate", "gate", "first", "second", "first"]
    );
}

#[test]
fn loops_include_both_endpoints_and_break_resumes_completed_once() {
    let mut graph = Graph::new();
    constant(&mut graph, "last", Value::Int(2));
    flow(&mut graph, "for", FlowControl::ForLoop);
    flow(&mut graph, "breakable", FlowControl::ForLoopWithBreak);
    for id in ["for", "breakable"] {
        graph.connect("last", "out", id, "last_index").unwrap();
    }
    graph.add_node(Node::new("index", NodeKind::ConsoleLog { prefix: None }));
    graph.connect("for", "index", "index", "in").unwrap();
    graph.connect_execution("for", "loop_body", "index").unwrap();
    graph.connect_execution("for", "completed", "breakable").unwrap();
    log_node(&mut graph, "body", "body");
    log_node(&mut graph, "done", "done");
    graph.connect_execution("breakable", "loop_body", "body").unwrap();
    graph.connect_execution_pin("body", "then", "breakable", "break").unwrap();
    graph.connect_execution("breakable", "completed", "done").unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(complete(&mut vm(graph, "for"), &mut host, 1), InvocationState::Completed(_)));
    assert_eq!(messages(&host), ["0", "1", "2", "body", "done"]);
}

#[test]
fn while_rechecks_after_body_changes_the_condition() {
    let variable = cell_id::SystemIdGenerator.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("read", NodeKind::GetVariable { variable, ty: ValueType::Bool }));
    graph.add_node(Node::new("clear", NodeKind::SetVariable { variable, ty: ValueType::Bool }));
    constant(&mut graph, "false", Value::Bool(false));
    flow(&mut graph, "while", FlowControl::WhileLoop);
    graph.connect("read", "out", "while", "condition").unwrap();
    graph.connect("false", "out", "clear", "value").unwrap();
    graph.connect_execution("while", "loop_body", "clear").unwrap();
    log_node(&mut graph, "done", "done");
    graph.connect_execution("while", "completed", "done").unwrap();
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Bool(true));
    assert!(matches!(complete(&mut vm(graph, "while"), &mut host, 1), InvocationState::Completed(_)));
    assert_eq!(host.variables[&variable], Value::Bool(false));
    assert_eq!(messages(&host), ["done"]);
}

#[test]
fn sequence_dispatches_ready_path_before_a_delay_resumes() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("delay", NodeKind::Delay));
    constant(&mut graph, "seconds", Value::Float(1.0));
    graph.connect("seconds", "out", "delay", "duration").unwrap();
    log_node(&mut graph, "later", "later");
    log_node(&mut graph, "now", "now");
    graph.connect_execution("delay", "completed", "later").unwrap();
    sequence(&mut graph, "seq", &[("delay", "exec"), ("now", "exec")]);
    let mut vm = vm(graph, "seq");
    let mut host = FakeHost::default();
    assert!(matches!(complete(&mut vm, &mut host, 1), InvocationState::Suspended(Suspension::Delay(_))));
    assert_eq!(messages(&host), ["now"]);
    vm.resume(ResumePayload::DelayElapsed).unwrap();
    assert!(matches!(complete(&mut vm, &mut host, 1), InvocationState::Completed(_)));
    assert_eq!(messages(&host), ["now", "later"]);
}

#[test]
fn looping_timeline_samples_both_boundaries_and_fires_each_event_once_per_pass() {
    use blueprint_definition::{
        TimelineDefinition, TimelineEventKey, TimelineFloatKey, TimelineTrack, TimelineTrackKind,
    };

    let definition = Arc::new(TimelineDefinition {
        length: 0.01,
        use_last_keyframe: false,
        auto_play: false,
        looping: true,
        ignore_time_dilation: false,
        tracks: vec![
            TimelineTrack {
                id: "sample".into(),
                name: "Sample".into(),
                kind: TimelineTrackKind::Float {
                    keys: vec![
                        TimelineFloatKey::linear(0.0, 0.0),
                        TimelineFloatKey::linear(0.01, 1.0),
                    ],
                },
            },
            TimelineTrack {
                id: "at_zero".into(),
                name: "At Zero".into(),
                kind: TimelineTrackKind::Event {
                    keys: vec![TimelineEventKey { time: 0.0 }],
                },
            },
            TimelineTrack {
                id: "at_end".into(),
                name: "At End".into(),
                kind: TimelineTrackKind::Event {
                    keys: vec![TimelineEventKey { time: 0.01 }],
                },
            },
        ],
    });
    for (input, start, end) in [
        ("play_from_start", ["0", "at_zero"], ["1", "at_end"]),
        ("reverse_from_end", ["1", "at_end"], ["0", "at_zero"]),
    ] {
        let mut graph = Graph::new();
        graph.add_node(Node::new("entry", NodeKind::BeginPlay));
        graph.add_node(Node::new(
            "timeline",
            NodeKind::Timeline(definition.clone()),
        ));
        graph.add_node(Node::new("update", NodeKind::ConsoleLog { prefix: None }));
        graph
            .connect_execution_pin("entry", "then", "timeline", input)
            .unwrap();
        graph.connect("timeline", "sample", "update", "in").unwrap();
        graph
            .connect_execution("timeline", "update", "update")
            .unwrap();
        for pin in ["at_zero", "at_end", "finished"] {
            log_node(&mut graph, pin, pin);
            graph.connect_execution("timeline", pin, pin).unwrap();
        }

        let mut late = vm(graph.clone(), "entry");
        let mut vm = vm(graph, "entry");
        let mut host = FakeHost::default();
        let mut expected = start.to_vec();
        let expected_delay = std::time::Duration::from_millis(10);
        for _ in 0..3 {
            assert!(matches!(
                complete(&mut vm, &mut host, 1),
                InvocationState::Suspended(Suspension::Delay(delay)) if delay == expected_delay
            ));
            assert_eq!(messages(&host), expected, "{input}");
            vm.resume(ResumePayload::DelayElapsed).unwrap();
            expected.extend(end);
            expected.extend(start);
        }

        // A single late wake crosses the same three wraps, with 5 ms to spare.
        let mut host = FakeHost {
            active_time: Some(std::time::Duration::from_secs(2)),
            ..Default::default()
        };
        assert_eq!(
            complete(&mut late, &mut host, 1),
            InvocationState::Suspended(Suspension::Delay(expected_delay))
        );
        host.active_time = Some(std::time::Duration::from_millis(2035));
        late.resume(ResumePayload::DelayElapsed).unwrap();
        assert_eq!(
            complete(&mut late, &mut host, 1),
            InvocationState::Suspended(Suspension::Delay(expected_delay / 2))
        );
        assert_eq!(messages(&host), expected, "{input}");

        // Even a huge backlog cannot consume more than the slice or outlive cancellation.
        host.active_time = Some(std::time::Duration::from_secs(3600));
        late.resume(ResumePayload::DelayElapsed).unwrap();
        let step = late.step(&mut host, 2);
        assert_eq!(step.steps_consumed, 2);
        assert_eq!(step.state, InvocationState::Yielded);
        late.cancel(&mut host);
        assert_eq!(late.step(&mut host, 100).state, InvocationState::Cancelled);
        assert_eq!(messages(&host), expected, "{input}");
    }
}

#[test]
fn sequence_can_stop_a_timeline_before_its_pending_delay() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "timeline",
        NodeKind::Timeline(Arc::new(blueprint_definition::TimelineDefinition {
            looping: true,
            ..Default::default()
        })),
    ));
    log_node(&mut graph, "update", "sample");
    log_node(&mut graph, "finished", "finished");
    graph
        .connect_execution("timeline", "update", "update")
        .unwrap();
    graph
        .connect_execution("timeline", "finished", "finished")
        .unwrap();
    sequence(
        &mut graph,
        "seq",
        &[("timeline", "play_from_start"), ("timeline", "stop")],
    );

    let mut host = FakeHost::default();
    assert!(matches!(
        complete(&mut vm(graph, "seq"), &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(messages(&host), ["sample"]);
}

#[test]
fn gate_can_start_open_and_flipflop_exposes_the_active_side() {
    let mut graph = Graph::new();
    flow(&mut graph, "gate", FlowControl::Gate);
    constant(&mut graph, "open", Value::Bool(false));
    graph.connect("open", "out", "gate", "start_closed").unwrap();
    flow(&mut graph, "flip", FlowControl::FlipFlop);
    graph.connect_execution("gate", "exit", "flip").unwrap();
    graph.add_node(Node::new("side", NodeKind::ConsoleLog { prefix: None }));
    graph.connect("flip", "is_a", "side", "in").unwrap();
    for pin in ["a", "b"] {
        graph.connect_execution("flip", pin, "side").unwrap();
    }
    sequence(&mut graph, "seq", &[("gate", "exec"), ("gate", "exec")]);
    let mut host = FakeHost::default();
    assert!(matches!(
        complete(&mut vm(graph, "seq"), &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(messages(&host), ["true", "false"]);
}

#[test]
fn random_multigate_visits_each_output_once_per_cycle() {
    let mut graph = Graph::new();
    flow(&mut graph, "multi", FlowControl::MultiGate { outputs: outputs(8) });
    constant(&mut graph, "random", Value::Bool(true));
    constant(&mut graph, "start", Value::Int(5));
    graph.connect("start", "out", "multi", "start_index").unwrap();
    graph.connect("random", "out", "multi", "is_random").unwrap();
    graph.connect("random", "out", "multi", "loop").unwrap();
    for i in 0..8 {
        let name = i.to_string();
        log_node(&mut graph, &name, &name);
        graph.connect_execution("multi", &format!("out_{i}"), &name).unwrap();
    }
    sequence(&mut graph, "seq", &[("multi", "exec"); 16]);
    let mut host = FakeHost::default();
    assert!(matches!(
        complete(&mut vm(graph, "seq"), &mut host, 1),
        InvocationState::Completed(_)
    ));
    let logs = messages(&host);
    assert_eq!(logs.len(), 16);
    for cycle in logs.chunks_exact(8) {
        assert_eq!(cycle[0], "5");
        assert_eq!(cycle.iter().collect::<std::collections::BTreeSet<_>>().len(), 8);
    }
}

#[test]
fn looping_timeline_dispatches_four_emitter_commands_for_thirty_seconds() {
    use HostOperation::*;
    use blueprint_definition::{
        TimelineDefinition, TimelineFloatKey, TimelineTrack, TimelineTrackKind,
    };

    let keys = || {
        vec![
            TimelineFloatKey::linear(0.0, 0.1),
            TimelineFloatKey::linear(2.0, 1.0),
        ]
    };
    let tracks = [
        (
            EffectSetEmitterSize,
            TimelineTrackKind::Float { keys: keys() },
        ),
        (
            EffectSetEmitterTint,
            TimelineTrackKind::Color {
                r: keys(),
                g: keys(),
                b: keys(),
                a: keys(),
            },
        ),
        (
            EffectSetEmitterVelocity,
            TimelineTrackKind::Vector {
                x: keys(),
                y: keys(),
                z: keys(),
            },
        ),
        (
            EffectSetEmitterRate,
            TimelineTrackKind::Float { keys: keys() },
        ),
    ];
    let mut graph = Graph::new();
    let mut ids = cell_id::SystemIdGenerator;
    let mut node_id = || ids.generate::<blueprint_definition::NodeId>().to_string();
    let timeline = node_id();
    let emitter = node_id();
    graph.add_node(Node::new("entry", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        &emitter,
        NodeKind::GetBinding {
            binding: cell_id::SystemIdGenerator.generate(),
            ty: ValueType::Handle,
        },
    ));
    graph.add_node(Node::new(
        &timeline,
        NodeKind::Timeline(Arc::new(TimelineDefinition {
            length: 2.0,
            looping: true,
            tracks: tracks
                .iter()
                .enumerate()
                .map(|(i, (_, kind))| TimelineTrack {
                    name: format!("Track {i}"),
                    id: format!("track_{i}"),
                    kind: kind.clone(),
                })
                .collect(),
            ..Default::default()
        })),
    ));
    graph
        .connect_execution_pin("entry", "then", &timeline, "play_from_start")
        .unwrap();
    let catalog = builtin_operation_specs();
    let mut specs = Vec::new();
    let mut previous = timeline.clone();
    for (i, (operation, _)) in tracks.into_iter().enumerate() {
        let spec = catalog.iter().find(|s| s.operation == operation).unwrap();
        let command = node_id();
        graph.add_node(Node::new(
            &command,
            NodeKind::HostCommand {
                operation,
                inputs: spec
                    .inputs
                    .iter()
                    .map(|p| (p.name.clone(), p.ty.clone()))
                    .collect(),
                outputs: BTreeMap::new(),
            },
        ));
        graph.connect(&emitter, "out", &command, "target").unwrap();
        graph
            .connect(
                &timeline,
                &format!("track_{i}"),
                &command,
                &spec.inputs[1].name,
            )
            .unwrap();
        graph
            .connect_execution(&previous, if i == 0 { "update" } else { "then" }, &command)
            .unwrap();
        previous = command;
        specs.push(spec.clone());
    }
    let (mut program, key) = program(graph, "entry", vec![]);
    program.required_specs = specs.clone();
    let mut host = FakeHost {
        specs,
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
    vm.set_debug_capture_policy(crate::DebugCapturePolicy::editor())
        .unwrap();
    for sample in 0..=1800 {
        let state = complete(&mut vm, &mut host, 64);
        assert!(
            matches!(state, InvocationState::Suspended(Suspension::Delay(_))),
            "sample {sample}: {state:?}"
        );
        // Each wrap additionally publishes the next loop's initial sample.
        assert_eq!(host.commands, 4 * (sample + 1 + sample / 120));
        if sample < 1800 {
            vm.resume(ResumePayload::DelayElapsed).unwrap();
        }
    }
    // The same invocation still consumes the original finite budget.
    vm.budget.retain(vm.budget.remaining_bytes()).unwrap();
    vm.resume(ResumePayload::DelayElapsed).unwrap();
    assert_eq!(
        complete(&mut vm, &mut host, 64),
        InvocationState::Faulted("execution retained data budget exhausted".into())
    );
    assert_eq!(host.commands, 7264);
}
