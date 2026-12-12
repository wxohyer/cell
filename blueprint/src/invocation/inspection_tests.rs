//! Core-only current-program fixtures. The integration owner runs these tests.
use super::*;
use crate::*;
use blueprint_definition::{DefinitionId, HandlerId, LocalVariableId, VariableId};
use cell_id::IdGenerator;

#[derive(Default)]
struct HostProbe {
    epoch: u64,
    queries: usize,
    commands: usize,
    specs: Vec<HostOperationSpec>,
}
impl Host for HostProbe {
    fn variable_get(&mut self, _: &InvocationScope, _: VariableId) -> Result<Value, String> {
        Err("not installed".into())
    }
    fn variable_set(&mut self, _: &InvocationScope, _: VariableId, _: Value) -> Result<(), String> {
        self.commands += 1;
        self.epoch += 1;
        Ok(())
    }
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        self.specs
            .iter()
            .find(|spec| spec.operation == operation)
            .cloned()
    }
    fn state_epoch(&self, _: &InvocationScope) -> u64 {
        self.epoch
    }
    fn query(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        self.queries += 1;
        Ok(BTreeMap::from([
            ("left".into(), Value::Int(self.epoch as i64)),
            ("right".into(), Value::Int(2)),
        ]))
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        self.commands += 1;
        self.epoch += 1;
        Ok(BTreeMap::from([
            ("left".into(), Value::Int(1)),
            ("right".into(), Value::Int(2)),
        ]))
    }
    fn begin_task(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        Err("not installed".into())
    }
}
fn invocation_scope() -> InvocationScope {
    let mut ids = cell_id::SystemIdGenerator;
    let run = ids.generate();
    let owner = OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let instance = InstanceHandle {
        owner,
        instance: ids.generate(),
        generation: 1,
    };
    InvocationScope {
        run,
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    }
}
fn mark(program: &mut CompiledProgram) {
    let mut ids = cell_id::SystemIdGenerator;
    for (graph, data) in &program.graphs {
        for node in data.nodes.values() {
            let source = SourceLocation {
                owner: program.owner,
                graph: *graph,
                node: Some(ids.generate()),
                pin: None,
                port: None,
            };
            program
                .sources
                .nodes
                .insert((*graph, node.id.clone()), source.clone());
            program
                .sources
                .debug_sources
                .insert((*graph, node.id.clone()), DebugSourceKind::Authored);
            for pin in node.input_types.keys().chain(node.output_types.keys()) {
                let mut pin_source = source.clone();
                pin_source.pin = Some(ids.generate());
                program
                    .sources
                    .pins
                    .insert((*graph, node.id.clone(), pin.clone()), pin_source);
            }
        }
    }
}
fn program(graph: Graph, entry: &str) -> (CompiledProgram, EntryKey) {
    let mut ids = cell_id::SystemIdGenerator;
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate::<DefinitionId>(),
    };
    let graph_id = ids.generate();
    let key = EntryKey::Handler(ids.generate::<HandlerId>());
    let mut program = CompiledProgram::new(owner);
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: entry.into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    mark(&mut program);
    (program, key)
}
fn vm(program: CompiledProgram, entry: EntryKey) -> ProgramInvocation {
    ProgramInvocation::new(
        Arc::new(program),
        entry,
        invocation_scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap()
}
fn paused(vm: &mut ProgramInvocation, host: &mut HostProbe) -> DebugPause {
    for _ in 0..10000 {
        match vm.step(host, 1).state {
            InvocationState::DebugPaused(pause) => return *pause,
            InvocationState::Ready | InvocationState::Yielded => {}
            state => panic!("expected pause, got {state:?}"),
        }
    }
    panic!("no pause")
}
fn until(
    vm: &mut ProgramInvocation,
    host: &mut HostProbe,
    node: &str,
    phase: DebugPhase,
) -> DebugPause {
    for _ in 0..200 {
        let pause = paused(vm, host);
        if pause.cursor.runtime_node == node && pause.cursor.phase == phase {
            return pause;
        }
        vm.debug_resume(pause.generation, DebugCommand::StepInto)
            .unwrap();
    }
    panic!("checkpoint not reached")
}
fn run(vm: &mut ProgramInvocation, host: &mut HostProbe, slice: u32) -> InvocationState {
    for _ in 0..10000 {
        let state = vm.step(host, slice).state;
        if !matches!(state, InvocationState::Ready | InvocationState::Yielded) {
            return state;
        }
    }
    panic!("did not finish")
}
fn pin(vm: &ProgramInvocation, node: &str, name: &str) -> SourceLocation {
    vm.program
        .debug_pin_sites()
        .into_iter()
        .find(|site| site.runtime_node == node && site.pin == name)
        .unwrap()
        .source
}
fn graph_with_output(value: Value) -> Graph {
    let mut graph = Graph::new();
    graph.add_node(Node::new("value", NodeKind::Const { value }));
    graph.add_node(Node::new(
        "output",
        NodeKind::Output {
            name: "result".into(),
            expected: ValueType::Any,
        },
    ));
    graph.connect("value", "out", "output", "in").unwrap();
    graph
}
fn pause_after_cached(vm: &mut ProgramInvocation, host: &mut HostProbe, node: &str) -> DebugPause {
    for _ in 0..1000 {
        vm.step(host, 1);
        if vm
            .frames
            .last()
            .is_some_and(|frame| frame.cache.keys().any(|(id, _)| id == node))
        {
            vm.debug_request_pause().unwrap();
            return paused(vm, host);
        }
    }
    panic!("value never cached")
}

#[test]
fn default_capture_is_disabled_and_does_not_change_legacy_budget_or_execution() {
    let (program, entry) = program(graph_with_output(Value::Int(5)), "output");
    let mut enabled = vm(program.clone(), entry);
    let mut baseline = vm(program, entry);
    let initial = enabled.retained_bytes();
    assert_eq!(
        enabled
            .debug_capture_policy_growth(&DebugCapturePolicy::default())
            .unwrap(),
        0
    );
    enabled
        .set_debug_capture_policy(Default::default())
        .unwrap();
    assert_eq!(enabled.retained_bytes(), initial);
    let mut host = HostProbe::default();
    assert_eq!(
        run(&mut enabled, &mut host, 1),
        run(&mut baseline, &mut host, 1)
    );
    assert_eq!(enabled.steps_used(), baseline.steps_used());
    assert_eq!(enabled.retained_bytes(), baseline.retained_bytes());
    let trace = enabled.debug_trace(128, 32768).unwrap();
    assert!(!trace.enabled);
    assert_eq!(trace.total, 0);
    assert!(trace.events.is_empty());
    assert!(
        enabled
            .debug_failure_snapshot("failure", Default::default())
            .is_err()
    );
}

#[test]
fn capture_preflight_is_atomic_and_separate_high_waters_are_not_recharged() {
    let (program, entry) = program(graph_with_output(Value::Int(5)), "output");
    assert!(
        ProgramInvocation::new(
            Arc::new(program.clone()),
            entry,
            invocation_scope(),
            Default::default(),
            ExecutionLimits {
                retained_bytes: 1,
                ..Default::default()
            },
        )
        .is_err()
    );
    // Preserve the original one-byte diagnostic increment after explicit base fees.
    let control = ProgramInvocation::base_control_bytes() + program.entries[&entry].node.len();
    let mut limited = ProgramInvocation::new(
        Arc::new(program.clone()),
        entry,
        invocation_scope(),
        Default::default(),
        ExecutionLimits {
            retained_bytes: control + 1,
            ..Default::default()
        },
    )
    .unwrap();
    let before = limited.retained_bytes();
    assert!(
        limited
            .set_debug_capture_policy(DebugCapturePolicy::editor())
            .is_err()
    );
    assert_eq!(limited.retained_bytes(), before);
    assert!(!limited.debug_trace(1, 1024).unwrap().enabled);
    let mut vm = vm(program, entry);
    let trace_only = DebugCapturePolicy {
        capture_faults: false,
        ..DebugCapturePolicy::editor()
    };
    let fault_only = DebugCapturePolicy {
        trace_events: 0,
        trace_bytes: 0,
        ..DebugCapturePolicy::editor()
    };
    let initial = vm.retained_bytes();
    let growth = vm.debug_capture_policy_growth(&trace_only).unwrap();
    vm.set_debug_capture_policy(trace_only).unwrap();
    assert_eq!(vm.retained_bytes(), initial + growth);
    assert_eq!(
        vm.debug_capture_policy_growth(&fault_only).unwrap(),
        2 * fault_only.fault_limits.bytes
    );
    vm.set_debug_capture_policy(fault_only).unwrap();
    let high_water = vm.retained_bytes();
    for _ in 0..10 {
        vm.set_debug_capture_policy(Default::default()).unwrap();
        vm.set_debug_capture_policy(DebugCapturePolicy::editor())
            .unwrap();
        assert_eq!(vm.retained_bytes(), high_water);
    }
}

#[test]
fn watch_distinguishes_not_evaluated_from_real_none_and_checks_exact_identity() {
    let (program, entry) = program(graph_with_output(Value::None), "output");
    let mut vm = vm(program, entry);
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = HostProbe::default();
    let before = paused(&mut vm, &mut host);
    let source = pin(&vm, "value", "out");
    assert_eq!(
        vm.debug_watch(
            before.generation,
            before.cursor.frame,
            &source,
            Default::default()
        )
        .unwrap()
        .state,
        DebugPinState::NotEvaluated
    );
    for mutate in 0..5 {
        let mut foreign = source.clone();
        match mutate {
            0 => foreign.owner.resource = cell_id::SystemIdGenerator.next_raw(),
            1 => foreign.graph = cell_id::SystemIdGenerator.generate(),
            2 => foreign.node = Some(cell_id::SystemIdGenerator.generate()),
            3 => foreign.pin = Some(cell_id::SystemIdGenerator.generate()),
            _ => foreign.port = Some(cell_id::SystemIdGenerator.generate()),
        }
        assert!(
            vm.debug_watch(
                before.generation,
                before.cursor.frame,
                &foreign,
                Default::default()
            )
            .is_err()
        );
    }
    assert!(
        vm.debug_watch(
            before.generation + 1,
            before.cursor.frame,
            &source,
            Default::default()
        )
        .is_err()
    );
    assert!(
        vm.debug_watch(
            before.generation,
            cell_id::SystemIdGenerator.generate(),
            &source,
            Default::default()
        )
        .is_err()
    );
    vm.debug_resume(before.generation, DebugCommand::Continue)
        .unwrap();
    let after = pause_after_cached(&mut vm, &mut host, "value");
    let steps = vm.steps_used();
    let bytes = vm.retained_bytes();
    let cached = vm
        .debug_watch(
            after.generation,
            after.cursor.frame,
            &source,
            Default::default(),
        )
        .unwrap();
    assert_eq!(cached.state, DebugPinState::Cached);
    assert_eq!(cached.value, Some(Value::None));
    let input = vm
        .debug_watch(
            after.generation,
            after.cursor.frame,
            &pin(&vm, "output", "in"),
            Default::default(),
        )
        .unwrap();
    assert_eq!(input.value, Some(Value::None));
    assert_eq!((vm.steps_used(), vm.retained_bytes()), (steps, bytes));
    assert_eq!((host.commands, host.queries), (0, 0));
}

#[test]
fn watch_truncates_values_before_clone_and_reports_unavailable_signature() {
    let (program, entry) = program(graph_with_output(Value::Str("x".repeat(8192))), "output");
    let mut vm = vm(program, entry);
    let mut host = HostProbe::default();
    let pause = pause_after_cached(&mut vm, &mut host, "value");
    let source = pin(&vm, "value", "out");
    let before = (vm.steps_used(), vm.retained_bytes());
    let row = vm
        .debug_watch(
            pause.generation,
            pause.cursor.frame,
            &source,
            DebugSnapshotLimits {
                bytes: 512,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(row.state, DebugPinState::Truncated);
    assert!(row.value.is_none());
    assert!(
        vm.debug_watch(
            pause.generation,
            pause.cursor.frame,
            &source,
            DebugSnapshotLimits {
                bytes: 1,
                ..Default::default()
            }
        )
        .is_err()
    );
    // Corrupted cached values cannot pretend to match a declared pin signature.
    vm.frames[0]
        .cache
        .insert(("value".into(), "out".into()), Value::Int(9));
    let row = vm
        .debug_watch(
            pause.generation,
            pause.cursor.frame,
            &source,
            Default::default(),
        )
        .unwrap();
    assert_eq!(row.state, DebugPinState::Unavailable);
    assert!(row.value.is_none());
    assert_eq!((vm.steps_used(), vm.retained_bytes()), before);
}

fn double_spec(operation: HostOperation) -> HostOperationSpec {
    HostOperationSpec {
        operation,
        version: 1,
        kind: operation.kind(),
        inputs: vec![],
        outputs: vec![
            HostParameter {
                name: "left".into(),
                ty: ValueType::Int,
                object_kind: None,
            },
            HostParameter {
                name: "right".into(),
                ty: ValueType::Int,
                object_kind: None,
            },
        ],
    }
}
#[test]
fn watch_respects_host_epoch_invalidation_and_reads_actual_sibling_outputs() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "query",
        NodeKind::HostQuery {
            operation: HostOperation::UiGetValue,
            inputs: Default::default(),
            outputs: BTreeMap::from([
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]),
        },
    ));
    graph.add_node(Node::new("sum", NodeKind::Add));
    graph.connect("query", "left", "sum", "lhs").unwrap();
    graph.connect("query", "right", "sum", "rhs").unwrap();
    let (mut program, entry) = program(graph, "sum");
    let spec = double_spec(HostOperation::UiGetValue);
    program.required_specs.push(spec.clone());
    let mut vm = vm(program, entry);
    let mut host = HostProbe {
        epoch: 10,
        specs: vec![spec],
        ..Default::default()
    };
    let pause = pause_after_cached(&mut vm, &mut host, "query");
    for (name, expected) in [("left", 10), ("right", 2)] {
        assert_eq!(
            vm.debug_watch(
                pause.generation,
                pause.cursor.frame,
                &pin(&vm, "query", name),
                Default::default()
            )
            .unwrap()
            .value,
            Some(Value::Int(expected))
        );
    }
    assert_eq!(host.queries, 1);
    vm.debug_resume(pause.generation, DebugCommand::Continue)
        .unwrap();
    host.epoch = 11;
    vm.step(&mut host, 1);
    vm.debug_request_pause().unwrap();
    let next = paused(&mut vm, &mut host);
    assert_eq!(
        vm.debug_watch(
            next.generation,
            next.cursor.frame,
            &pin(&vm, "query", "left"),
            Default::default()
        )
        .unwrap()
        .state,
        DebugPinState::NotEvaluated
    );
    assert_eq!(host.queries, 1);
}

#[test]
fn effect_outputs_are_visit_specific_and_watch_never_replays_effects() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "effect",
        NodeKind::HostCommand {
            operation: HostOperation::UiSetText,
            inputs: Default::default(),
            outputs: BTreeMap::from([
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]),
        },
    ));
    graph.connect_execution("begin", "then", "effect").unwrap();
    graph.connect_execution("effect", "then", "effect").unwrap();
    let (mut program, entry) = program(graph, "begin");
    let graph = program.entries[&entry].graph;
    let point = program.sources.nodes[&(graph, "effect".into())].clone();
    let spec = double_spec(HostOperation::UiSetText);
    program.required_specs.push(spec.clone());
    let mut vm = vm(program, entry);
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = HostProbe {
        specs: vec![spec],
        ..Default::default()
    };
    let after = until(&mut vm, &mut host, "effect", DebugPhase::AfterEffect);
    for (name, value) in [("left", 1), ("right", 2)] {
        assert_eq!(
            vm.debug_watch(
                after.generation,
                after.cursor.frame,
                &pin(&vm, "effect", name),
                Default::default()
            )
            .unwrap()
            .value,
            Some(Value::Int(value))
        );
    }
    vm.set_debug_policy(DebugPolicy {
        breakpoints: vec![point],
        ..Default::default()
    })
    .unwrap();
    vm.debug_resume(after.generation, DebugCommand::Continue)
        .unwrap();
    let next = paused(&mut vm, &mut host);
    assert!(next.cursor.ordinal > after.cursor.ordinal);
    assert_eq!(
        vm.debug_watch(
            next.generation,
            next.cursor.frame,
            &pin(&vm, "effect", "left"),
            Default::default()
        )
        .unwrap()
        .state,
        DebugPinState::NotEvaluated
    );
    assert_eq!(host.commands, 1);
}

fn calls() -> (CompiledProgram, EntryKey, GraphId, PortId) {
    let mut ids = cell_id::SystemIdGenerator;
    let export = ids.generate();
    let argument: PortId = ids.generate();
    let result: PortId = ids.generate();
    let mut root = Graph::new();
    root.add_node(Node::new("begin", NodeKind::BeginPlay));
    root.add_node(Node::new(
        "argument",
        NodeKind::Const {
            value: Value::Int(41),
        },
    ));
    root.add_node(Node::new(
        "call",
        NodeKind::CallFunction {
            export,
            purity: FunctionPurity::Impure,
            inputs: BTreeMap::from([(argument.to_string(), ValueType::Int)]),
            outputs: BTreeMap::from([(result.to_string(), ValueType::Int)]),
        },
    ));
    root.connect("argument", "out", "call", &argument.to_string())
        .unwrap();
    root.connect_execution("begin", "then", "call").unwrap();
    let (mut program, entry) = program(root, "begin");
    program.entries.get_mut(&entry).unwrap().outputs = vec![EntryPort {
        id: result,
        name: "result".into(),
        ty: ValueType::Int,
    }];
    let graph: GraphId = ids.generate();
    let mut child = Graph::new();
    child.add_node(Node::new("child", NodeKind::BeginPlay));
    child.add_node(Node::new(
        "binding",
        NodeKind::Input {
            name: argument.to_string(),
            ty: ValueType::Int,
        },
    ));
    child.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Int)]),
        },
    ));
    child
        .connect("binding", "out", "return", &result.to_string())
        .unwrap();
    child.connect_execution("child", "then", "return").unwrap();
    program.graphs.insert(graph, Arc::new(child));
    program.entries.insert(
        EntryKey::Function(export),
        CompiledEntry {
            graph,
            node: "child".into(),
            inputs: vec![EntryPort {
                id: argument,
                name: "argument".into(),
                ty: ValueType::Int,
            }],
            outputs: vec![EntryPort {
                id: result,
                name: "result".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let local: LocalVariableId = ids.generate();
    program.locals.insert(
        graph,
        BTreeMap::from([(
            local,
            CompiledLocalVariable {
                id: local,
                name: "local".into(),
                data_type: ValueType::Int,
                default: Value::Int(3),
            },
        )]),
    );
    mark(&mut program);
    let mut source = program.sources.nodes[&(graph, "child".into())].clone();
    source.pin = Some(ids.generate());
    source.port = Some(argument);
    program
        .sources
        .nodes
        .insert((graph, "binding".into()), source.clone());
    program
        .sources
        .pins
        .insert((graph, "binding".into(), "out".into()), source);
    program
        .sources
        .debug_sources
        .insert((graph, "binding".into()), DebugSourceKind::ParameterBinding);
    (program, entry, graph, result)
}

#[test]
fn catalog_uses_real_parameter_bindings_and_never_generated_default_or_fake_ports() {
    let (mut program, _, graph, _) = calls();
    let source = program.sources.pins[&(graph, "binding".into(), "out".into())].clone();
    assert_eq!(
        program
            .debug_pin_sites()
            .iter()
            .filter(|site| site.source == source)
            .count(),
        1
    );
    assert!(
        !program
            .debug_sites()
            .iter()
            .any(|site| site.runtime_node == "binding")
    );
    program
        .sources
        .debug_sources
        .insert((graph, "binding".into()), DebugSourceKind::GeneratedDefault);
    assert!(
        !program
            .debug_pin_sites()
            .iter()
            .any(|site| site.source == source)
    );
    program
        .sources
        .debug_sources
        .insert((graph, "binding".into()), DebugSourceKind::ParameterBinding);
    let mut fake = source.clone();
    fake.port = Some(cell_id::SystemIdGenerator.generate());
    program
        .sources
        .nodes
        .insert((graph, "binding".into()), fake.clone());
    program
        .sources
        .pins
        .insert((graph, "binding".into(), "out".into()), fake);
    assert!(
        !program
            .debug_pin_sites()
            .iter()
            .any(|site| site.runtime_node == "binding")
    );
}

#[test]
fn stack_has_actual_pending_call_arguments_locals_outputs_and_retires_child_identity() {
    let (program, entry, _, _) = calls();
    let mut vm = vm(program, entry);
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = HostProbe::default();
    let child = until(&mut vm, &mut host, "child", DebugPhase::BeforeNode);
    let snapshot = vm
        .debug_snapshot(child.generation, Default::default())
        .unwrap();
    assert_eq!(snapshot.frames.len(), 2);
    assert_eq!(snapshot.frames[0].arguments[0].value, Some(Value::Int(41)));
    assert_eq!(snapshot.frames[0].locals[0].value, Some(Value::Int(3)));
    assert_eq!(snapshot.frames[0].local_epoch, 0);
    let parent = &snapshot.frames[1];
    assert_eq!(
        parent.source,
        Some(vm.program.sources.nodes[&(parent.graph, "call".into())].clone())
    );
    let binding = pin(&vm, "binding", "out");
    assert_eq!(
        vm.debug_watch(
            child.generation,
            child.cursor.frame,
            &binding,
            Default::default()
        )
        .unwrap()
        .value,
        Some(Value::Int(41))
    );
    assert!(
        vm.debug_watch(child.generation, parent.frame, &binding, Default::default())
            .is_err()
    );
    vm.debug_resume(child.generation, DebugCommand::StepOut)
        .unwrap();
    let returned = paused(&mut vm, &mut host);
    assert_eq!(returned.cursor.phase, DebugPhase::CallReturn);
    assert!(
        vm.debug_watch(
            returned.generation,
            child.cursor.frame,
            &binding,
            Default::default()
        )
        .is_err()
    );
    assert_eq!(
        vm.debug_snapshot(returned.generation, Default::default())
            .unwrap()
            .frames[0]
            .outputs[0]
            .value,
        Some(Value::Int(41))
    );
    assert_eq!((host.commands, host.queries), (0, 0));
}

#[test]
fn trace_records_without_breakpoints_is_slice_independent_and_deduplicates_resume() {
    let (program, entry, _, _) = calls();
    let mut histories = Vec::new();
    for slice in [1, 1000] {
        let mut vm = vm(program.clone(), entry);
        vm.set_debug_capture_policy(DebugCapturePolicy::editor())
            .unwrap();
        assert!(matches!(
            run(&mut vm, &mut HostProbe::default(), slice),
            InvocationState::Completed(_)
        ));
        let trace = vm.debug_trace(128, 32768).unwrap();
        assert!(trace.enabled);
        assert!(
            trace
                .events
                .iter()
                .any(|event| event.cursor.phase == DebugPhase::CallEnter)
        );
        assert!(
            trace
                .events
                .iter()
                .any(|event| event.cursor.phase == DebugPhase::CallReturn)
        );
        assert!(
            trace
                .events
                .iter()
                .all(|event| event.cursor.runtime_node != "binding")
        );
        let mut unique = std::collections::HashSet::new();
        for event in &trace.events {
            assert!(unique.insert((
                event.cursor.frame,
                event.cursor.runtime_node.clone(),
                event.cursor.ordinal,
                event.cursor.phase
            )));
        }
        histories.push(
            trace
                .events
                .into_iter()
                .map(|event| {
                    (
                        event.cursor.runtime_node,
                        event.cursor.ordinal,
                        event.cursor.phase,
                    )
                })
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(histories[0], histories[1]);
    let mut vm = vm(program, entry);
    vm.set_debug_capture_policy(DebugCapturePolicy::editor())
        .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = HostProbe::default();
    let pause = paused(&mut vm, &mut host);
    let before = vm.debug_trace(128, 32768).unwrap().total;
    vm.debug_resume(pause.generation, DebugCommand::Continue)
        .unwrap();
    vm.step(&mut host, 1);
    assert_eq!(vm.debug_trace(128, 32768).unwrap().total, before);
}

#[test]
fn trace_ring_row_and_byte_bounds_and_clear_preserve_cumulative_sequence() {
    let (program, entry, _, _) = calls();
    let mut vm = vm(program, entry);
    let cost = std::mem::size_of::<DebugTraceRecord>() + 16;
    vm.set_debug_capture_policy(DebugCapturePolicy {
        trace_events: 2,
        trace_bytes: cost * 2,
        ..Default::default()
    })
    .unwrap();
    let mut host = HostProbe::default();
    run(&mut vm, &mut host, 1);
    let trace = vm.debug_trace(2, 32768).unwrap();
    assert!(trace.events.len() <= 2);
    assert!(trace.dropped > 0);
    assert!(trace.truncated);
    assert_eq!(trace.total, trace.dropped + trace.events.len() as u64);
    let header = std::mem::size_of::<DebugTraceSnapshot>();
    let empty = vm.debug_trace(2, header).unwrap();
    assert!(empty.events.is_empty());
    assert!(empty.truncated);
    let one = vm.debug_trace(1, 32768).unwrap();
    assert_eq!(one.events.len(), 1);
    assert_eq!(one.events[0].sequence, trace.total);
    let before = (vm.steps_used(), vm.retained_bytes());
    vm.clear_debug_trace().unwrap();
    let cleared = vm.debug_trace(2, 32768).unwrap();
    assert_eq!(cleared.total, trace.total);
    assert_eq!(cleared.dropped, trace.total);
    assert!(cleared.events.is_empty());
    assert_eq!((vm.steps_used(), vm.retained_bytes()), before);
}

#[test]
fn loop_trace_keeps_distinct_actual_visits() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "count",
        NodeKind::Const {
            value: Value::Int(3),
        },
    ));
    graph.add_node(Node::new(
        "body",
        NodeKind::Const {
            value: Value::Int(7),
        },
    ));
    graph.add_node(Node::new("loop", NodeKind::Loop));
    graph.connect("count", "out", "loop", "count").unwrap();
    graph.connect("body", "out", "loop", "body").unwrap();
    let (program, entry) = program(graph, "loop");
    let mut vm = vm(program, entry);
    vm.set_debug_capture_policy(DebugCapturePolicy::editor())
        .unwrap();
    run(&mut vm, &mut HostProbe::default(), 1);
    let trace = vm.debug_trace(128, 32768).unwrap();
    let visits = trace
        .events
        .iter()
        .filter(|event| event.cursor.runtime_node == "body")
        .map(|event| event.cursor.ordinal)
        .collect::<Vec<_>>();
    assert_eq!(visits.len(), 3);
    assert!(visits.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn fault_preserves_actual_operands_source_and_reserved_capture_after_budget_exhaustion() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "duration",
        NodeKind::Const {
            value: Value::Float(-1.),
        },
    ));
    graph.add_node(Node::new("delay", NodeKind::Delay));
    graph
        .connect("duration", "out", "delay", "duration")
        .unwrap();
    let (program, entry) = program(graph, "delay");
    let mut vm = vm(program, entry);
    vm.set_debug_capture_policy(DebugCapturePolicy::editor())
        .unwrap();
    assert!(matches!(
        run(&mut vm, &mut HostProbe::default(), 1),
        InvocationState::Faulted(_)
    ));
    let bytes = vm.budget.remaining_bytes();
    vm.budget.retain(bytes).unwrap();
    let before = (vm.steps_used(), vm.retained_bytes());
    let snapshot = vm
        .debug_failure_snapshot(&"故障".repeat(20000), Default::default())
        .unwrap();
    assert_eq!(snapshot.frames.len(), 1);
    assert_eq!(
        snapshot.source.as_ref().unwrap().node,
        vm.program.sources.nodes[&(vm.frames[0].graph_id, "delay".into())].node
    );
    assert!(
        snapshot
            .pins
            .iter()
            .any(|pin| pin.value == Some(Value::Float(-1.)))
    );
    assert!(
        snapshot.frames[0]
            .temporaries
            .iter()
            .any(|row| row.name == "duration" && row.value == Some(Value::Float(-1.)))
    );
    assert!(snapshot.message.len() <= 1024);
    assert!(snapshot.truncated);
    assert_eq!((vm.steps_used(), vm.retained_bytes()), before);
}

#[test]
fn failure_snapshot_accepts_still_paused_install_context_and_bounds_all_rows() {
    let (program, entry, _, _) = calls();
    let mut vm = vm(program, entry);
    vm.set_debug_capture_policy(DebugCapturePolicy::editor())
        .unwrap();
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = HostProbe::default();
    let child = until(&mut vm, &mut host, "child", DebugPhase::BeforeNode);
    let before = (vm.steps_used(), vm.retained_bytes());
    let snapshot = vm
        .debug_failure_snapshot(
            "host installation failure",
            DebugSnapshotLimits {
                frames: 1,
                values: 1,
                bytes: 4096,
            },
        )
        .unwrap();
    assert_eq!(snapshot.frames.len(), 1);
    assert_eq!(snapshot.frames[0].frame, child.cursor.frame);
    let rows = snapshot.pins.len()
        + snapshot
            .frames
            .iter()
            .map(|frame| {
                frame.arguments.len()
                    + frame.locals.len()
                    + frame.outputs.len()
                    + frame.temporaries.len()
            })
            .sum::<usize>();
    assert!(rows <= 1);
    assert!(snapshot.truncated);
    assert_eq!((vm.steps_used(), vm.retained_bytes()), before);
    assert!(matches!(vm.state(), InvocationState::DebugPaused(_)));
    vm.cancel(&mut host);
    assert!(
        vm.debug_failure_snapshot("after cleanup", Default::default())
            .is_err()
    );
}

#[test]
fn recursive_fault_frames_keep_distinct_identities_and_real_pending_calls() {
    check_recursive_fault(4);
    check_recursive_fault(64);
}

fn check_recursive_fault(depth: usize) {
    let mut ids = cell_id::SystemIdGenerator;
    let export = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "recurse",
        NodeKind::CallFunction {
            export,
            purity: FunctionPurity::Impure,
            inputs: Default::default(),
            outputs: Default::default(),
        },
    ));
    graph.connect_execution("begin", "then", "recurse").unwrap();
    let (mut program, entry) = program(graph, "begin");
    let graph = program.entries[&entry].graph;
    program
        .entries
        .insert(EntryKey::Function(export), program.entries[&entry].clone());
    let local: LocalVariableId = ids.generate();
    program.locals.insert(
        graph,
        BTreeMap::from([(
            local,
            CompiledLocalVariable {
                id: local,
                name: "local".into(),
                data_type: ValueType::Int,
                default: Value::Int(1),
            },
        )]),
    );
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        entry,
        invocation_scope(),
        Default::default(),
        ExecutionLimits {
            depth,
            ..Default::default()
        },
    )
    .unwrap();
    vm.set_debug_capture_policy(DebugCapturePolicy::editor())
        .unwrap();
    assert!(matches!(
        run(&mut vm, &mut HostProbe::default(), 1),
        InvocationState::Faulted(_)
    ));
    let snapshot = vm
        .debug_failure_snapshot("depth exhausted", Default::default())
        .unwrap();
    assert_eq!(snapshot.frames.len(), depth);
    assert_eq!(
        snapshot
            .frames
            .iter()
            .map(|frame| frame.frame)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        depth
    );
    let node = vm.program.sources.nodes[&(graph, "recurse".into())].node;
    assert!(
        snapshot
            .frames
            .iter()
            .all(|frame| frame.source.as_ref().unwrap().node == node)
    );
    assert!(
        snapshot
            .frames
            .iter()
            .all(|frame| frame.locals[0].value == Some(Value::Int(1)))
    );
    let trace = vm.debug_trace(128, 32768).unwrap();
    assert!(
        trace
            .events
            .iter()
            .filter(|event| event.cursor.runtime_node == "begin")
            .map(|event| event.cursor.frame)
            .collect::<std::collections::HashSet<_>>()
            .len()
            >= 4
    );
}

#[test]
fn local_epoch_write_and_following_demand_observe_the_actual_frame_value() {
    let mut ids = cell_id::SystemIdGenerator;
    let variable: LocalVariableId = ids.generate();
    let output: PortId = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "seven",
        NodeKind::Const {
            value: Value::Int(7),
        },
    ));
    graph.add_node(Node::new(
        "write",
        NodeKind::SetLocal {
            variable,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "read",
        NodeKind::GetLocal {
            variable,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(output.to_string(), ValueType::Int)]),
        },
    ));
    graph.connect("seven", "out", "write", "value").unwrap();
    graph
        .connect("read", "out", "return", &output.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "write").unwrap();
    graph.connect_execution("write", "then", "return").unwrap();
    let (mut program, entry) = program(graph, "begin");
    let graph = program.entries[&entry].graph;
    program.locals.insert(
        graph,
        BTreeMap::from([(
            variable,
            CompiledLocalVariable {
                id: variable,
                name: "local".into(),
                data_type: ValueType::Int,
                default: Value::Int(1),
            },
        )]),
    );
    let mut vm = vm(program, entry);
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = HostProbe::default();
    let written = until(&mut vm, &mut host, "write", DebugPhase::AfterEffect);
    let snapshot = vm
        .debug_snapshot(written.generation, Default::default())
        .unwrap();
    assert_eq!(snapshot.frames[0].local_epoch, 1);
    assert_eq!(snapshot.frames[0].locals[0].value, Some(Value::Int(7)));
    assert_eq!(
        vm.debug_watch(
            written.generation,
            written.cursor.frame,
            &pin(&vm, "read", "out"),
            Default::default()
        )
        .unwrap()
        .state,
        DebugPinState::NotEvaluated
    );
    vm.debug_resume(written.generation, DebugCommand::StepInto)
        .unwrap();
    let reading = until(&mut vm, &mut host, "return", DebugPhase::BeforeEffect);
    assert_eq!(
        vm.debug_watch(
            reading.generation,
            reading.cursor.frame,
            &pin(&vm, "read", "out"),
            Default::default()
        )
        .unwrap()
        .value,
        Some(Value::Int(7))
    );
    assert_eq!((host.commands, host.queries), (0, 0));
}

#[test]
fn clearing_active_trace_preserves_next_sequence_and_tiny_capture_drops_before_clone() {
    let (program, entry, _, _) = calls();
    let mut active = vm(program.clone(), entry);
    active
        .set_debug_capture_policy(DebugCapturePolicy::editor())
        .unwrap();
    active
        .set_debug_policy(DebugPolicy {
            stop_on_entry: true,
            ..Default::default()
        })
        .unwrap();
    let mut host = HostProbe::default();
    let pause = paused(&mut active, &mut host);
    let old_total = active.debug_trace(128, 32768).unwrap().total;
    active.clear_debug_trace().unwrap();
    active
        .debug_resume(pause.generation, DebugCommand::Continue)
        .unwrap();
    run(&mut active, &mut host, 1);
    let trace = active.debug_trace(128, 32768).unwrap();
    assert!(trace.events.iter().all(|event| event.sequence > old_total));
    assert!(trace.dropped >= old_total);
    let mut tiny = vm(program, entry);
    tiny.set_debug_capture_policy(DebugCapturePolicy {
        trace_events: 1,
        trace_bytes: 1,
        ..Default::default()
    })
    .unwrap();
    run(&mut tiny, &mut HostProbe::default(), 1);
    let trace = tiny.debug_trace(128, 32768).unwrap();
    assert!(trace.events.is_empty());
    assert!(trace.total > 0);
    assert_eq!(trace.total, trace.dropped);
    assert!(trace.truncated);
}

#[test]
fn duplicate_real_pin_mappings_choose_one_stable_canonical_binding() {
    let (mut program, _, graph, _) = calls();
    let source = program.sources.pins[&(graph, "binding".into(), "out".into())].clone();
    let original = program.graphs[&graph].nodes["binding"].clone();
    let mut alias = original;
    alias.id = "binding_alias".into();
    Arc::make_mut(program.graphs.get_mut(&graph).unwrap()).add_node(alias);
    program
        .sources
        .nodes
        .insert((graph, "binding_alias".into()), source.clone());
    program.sources.pins.insert(
        (graph, "binding_alias".into(), "out".into()),
        source.clone(),
    );
    program.sources.debug_sources.insert(
        (graph, "binding_alias".into()),
        DebugSourceKind::ParameterBinding,
    );
    let sites = program.debug_pin_sites();
    let matches = sites
        .iter()
        .filter(|site| site.source == source)
        .collect::<Vec<_>>();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].runtime_node, "binding");
}
