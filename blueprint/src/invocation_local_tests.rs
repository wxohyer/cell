use super::*;
use crate::*;
use blueprint_definition::LocalVariableId;
fn recursive_local_fixture() -> (CompiledProgram, EntryKey, PortId, PortId, LocalVariableId) {
    let mut ids = cell_id::SystemIdGenerator;
    let export = ids.generate();
    let n: PortId = ids.generate();
    let out: PortId = ids.generate();
    let local: LocalVariableId = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "n",
        NodeKind::Input {
            name: n.to_string(),
            ty: ValueType::Int,
        },
    ));
    constant(&mut graph, "one", Value::Int(1));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetLocal {
            variable: local,
            ty: ValueType::Int,
        },
    ));
    graph.connect("n", "out", "set", "value").unwrap();
    graph.connect_execution("begin", "then", "set").unwrap();
    graph.add_node(Node::new("less", NodeKind::Less));
    graph.connect("n", "out", "less", "lhs").unwrap();
    graph.connect("one", "out", "less", "rhs").unwrap();
    graph.add_node(Node::new("branch", NodeKind::Branch));
    graph.connect("less", "out", "branch", "condition").unwrap();
    graph.connect_execution("set", "then", "branch").unwrap();
    graph.add_node(Node::new("minus", NodeKind::Subtract));
    graph.connect("n", "out", "minus", "lhs").unwrap();
    graph.connect("one", "out", "minus", "rhs").unwrap();
    graph.add_node(Node::new(
        "call",
        NodeKind::CallFunction {
            purity: Default::default(),
            export,
            inputs: BTreeMap::from([(n.to_string(), ValueType::Int)]),
            outputs: BTreeMap::from([(out.to_string(), ValueType::Int)]),
        },
    ));
    graph
        .connect("minus", "out", "call", &n.to_string())
        .unwrap();
    graph.connect_execution("branch", "false", "call").unwrap();
    graph.add_node(Node::new(
        "get",
        NodeKind::GetLocal {
            variable: local,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(out.to_string(), ValueType::Int)]),
        },
    ));
    graph
        .connect("get", "out", "return", &out.to_string())
        .unwrap();
    graph.connect_execution("branch", "true", "return").unwrap();
    graph.connect_execution("call", "then", "return").unwrap();
    let (mut p, old) = program(graph, "begin", vec![]);
    let mut entry = p.entries.remove(&old).unwrap();
    entry.inputs = vec![EntryPort {
        id: n,
        name: "depth".into(),
        ty: ValueType::Int,
    }];
    entry.outputs = vec![EntryPort {
        id: out,
        name: "result".into(),
        ty: ValueType::Int,
    }];
    let graph = entry.graph;
    p.entries.insert(EntryKey::Function(export), entry);
    p.locals.insert(
        graph,
        BTreeMap::from([(
            local,
            CompiledLocalVariable {
                id: local,
                name: "scratch".into(),
                data_type: ValueType::Int,
                default: Value::Int(0),
            },
        )]),
    );
    for (graph, nodes) in &p.graphs {
        for node in nodes.nodes.values() {
            p.sources.nodes.insert(
                (*graph, node.id.clone()),
                SourceLocation {
                    owner: p.owner,
                    graph: *graph,
                    node: Some(ids.generate()),
                    pin: None,
                    port: None,
                },
            );
            p.sources
                .debug_sources
                .insert((*graph, node.id.clone()), DebugSourceKind::Authored);
        }
    }
    (p, EntryKey::Function(export), n, out, local)
}
#[test]
fn recursive_graph_locals_have_distinct_frames_and_do_not_overwrite_caller() {
    let (p, key, n, out, local) = recursive_local_fixture();
    let source = p
        .sources
        .nodes
        .values()
        .find(|source| source.node.is_some())
        .unwrap()
        .clone();
    let _ = source;
    let program = Arc::new(p);
    let mut vm = ProgramInvocation::new(
        program.clone(),
        key,
        scope(),
        BTreeMap::from([(n, Value::Int(1))]),
        Default::default(),
    )
    .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost::default();
    let mut saw_both = false;
    for _ in 0..100 {
        let state = complete(&mut vm, &mut host, 1);
        match state {
            InvocationState::DebugPaused(pause) => {
                let snapshot = vm
                    .debug_snapshot(pause.generation, Default::default())
                    .unwrap();
                if snapshot.frames.len() == 2
                    && snapshot.frames[0]
                        .locals
                        .iter()
                        .any(|value| value.id == local && value.value == Some(Value::Int(0)))
                    && snapshot.frames[1]
                        .locals
                        .iter()
                        .any(|value| value.id == local && value.value == Some(Value::Int(1)))
                {
                    assert_ne!(snapshot.frames[0].frame, snapshot.frames[1].frame);
                    saw_both = true;
                }
                vm.debug_resume(pause.generation, DebugCommand::StepInto)
                    .unwrap();
            }
            InvocationState::Completed(values) => {
                assert_eq!(values[&out], Value::Int(1));
                assert!(saw_both);
                assert!(vm.frames.is_empty());
                break;
            }
            state => panic!("unexpected {state:?}"),
        }
    }
    assert!(saw_both);
    let mut second = ProgramInvocation::new(
        program,
        key,
        scope(),
        BTreeMap::from([(n, Value::Int(2))]),
        Default::default(),
    )
    .unwrap();
    assert!(
        matches!(complete(&mut second,&mut host,1),InvocationState::Completed(values) if values[&out]==Value::Int(2))
    );
    assert!(host.variables.is_empty());
}
#[test]
fn local_defaults_reject_runtime_refs_and_nodes_cannot_reach_other_graph() {
    let (mut p, key, _, _, local) = recursive_local_fixture();
    let graph = p.entries[&key].graph;
    p.locals
        .get_mut(&graph)
        .unwrap()
        .get_mut(&local)
        .unwrap()
        .default = Value::Handle(RuntimeHandle::Owner(scope().owner));
    p.locals
        .get_mut(&graph)
        .unwrap()
        .get_mut(&local)
        .unwrap()
        .data_type = ValueType::Handle;
    assert!(p.validate().is_err());
    let (mut p, key, _, _, local) = recursive_local_fixture();
    let graph = p.entries[&key].graph;
    let vars = p.locals.remove(&graph).unwrap();
    p.locals.insert(cell_id::SystemIdGenerator.generate(), vars);
    assert!(p.validate().is_err());
    let _ = local;
}
#[test]
fn local_defaults_charge_each_real_frame_and_return_does_not_reset_budget() {
    let (p, key, n, _, _) = recursive_local_fixture();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        BTreeMap::from([(n, Value::Int(3))]),
        ExecutionLimits {
            steps: 40,
            ..Default::default()
        },
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert!(
        matches!(complete(&mut vm,&mut host,1),InvocationState::Faulted(message) if message.contains("budget"))
    );
    assert_eq!(vm.steps_used(), 40);
}

#[test]
fn set_local_invalidates_only_frame_data_cache_and_task_frames_start_fresh() {
    let mut ids = cell_id::SystemIdGenerator;
    let local: LocalVariableId = ids.generate();
    let out: PortId = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    constant(&mut graph, "one", Value::Int(1));
    graph.add_node(Node::new(
        "get",
        NodeKind::GetLocal {
            variable: local,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new("add", NodeKind::Add));
    graph.connect("get", "out", "add", "lhs").unwrap();
    graph.connect("one", "out", "add", "rhs").unwrap();
    for name in ["set1", "set2"] {
        graph.add_node(Node::new(
            name,
            NodeKind::SetLocal {
                variable: local,
                ty: ValueType::Int,
            },
        ));
        graph.connect("add", "sum", name, "value").unwrap();
    }
    graph.connect_execution("begin", "then", "set1").unwrap();
    graph.connect_execution("set1", "then", "set2").unwrap();
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(out.to_string(), ValueType::Int)]),
        },
    ));
    graph
        .connect("get", "out", "return", &out.to_string())
        .unwrap();
    graph.connect_execution("set2", "then", "return").unwrap();
    let (mut p, key) = program(
        graph,
        "begin",
        vec![EntryPort {
            id: out,
            name: "result".into(),
            ty: ValueType::Int,
        }],
    );
    let graph = p.entries[&key].graph;
    p.locals.insert(
        graph,
        BTreeMap::from([(
            local,
            CompiledLocalVariable {
                id: local,
                name: "count".into(),
                data_type: ValueType::Int,
                default: Value::Int(0),
            },
        )]),
    );
    let p = Arc::new(p);
    let mut first = ProgramInvocation::new(
        p.clone(),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let mut second =
        ProgramInvocation::new(p, key, scope(), Default::default(), Default::default()).unwrap();
    let mut host = FakeHost::default();
    assert!(
        matches!(complete(&mut first,&mut host,1),InvocationState::Completed(values) if values[&out]==Value::Int(2))
    );
    assert!(
        matches!(complete(&mut second,&mut host,1),InvocationState::Completed(values) if values[&out]==Value::Int(2))
    );
    assert!(host.variables.is_empty());
}
