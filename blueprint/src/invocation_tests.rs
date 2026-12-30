use super::*;
use crate::{DebugInstallIdentity, Graph, Node, NodeKind};
use blueprint_definition::{DefinitionId, EventId, GraphId, HandlerId, PortId, VariableId};
use cell_id::IdGenerator;
use std::collections::{BTreeMap, HashMap};
#[path = "invocation_flow_tests.rs"]
mod flow_tests;
#[path = "invocation_function_tests.rs"]
mod function_tests;
#[path = "invocation_public_sync_tests.rs"]
mod public_sync_tests;
#[derive(Default)]
struct FakeHost {
    active_time: Option<std::time::Duration>,
    variables: HashMap<VariableId, Value>,
    epoch: u64,
    commands: usize,
    queries: usize,
    tasks: usize,
    retained_receipts: Vec<(InvocationScope, usize)>,
    cancelled: usize,
    messages: Vec<RuntimeMessage>,
    reject_messages: bool,
    specs: Vec<HostOperationSpec>,
    calls: Vec<EffectCallId>,
    safe_point: bool,
    boundary_after_command: bool,
    install_after_command: bool,
    last_install: Option<DebugInstallIdentity>,
}
impl Host for FakeHost {
    fn active_time(&self) -> Option<std::time::Duration> {
        self.active_time
    }

    fn debug_install_identity(
        &self,
        _: &InvocationScope,
        _: &EffectCallId,
    ) -> Result<Option<DebugInstallIdentity>, String> {
        Ok(self.last_install.clone())
    }
    fn publish_messages(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        assert!(
            messages
                .iter()
                .all(|m| m.scope == *scope && m.call == *call)
        );
        assert_eq!(self.retained_receipts.last().map(|v| v.0), Some(*scope));
        if self.reject_messages {
            return Err("runtime message host budget exhausted".into());
        }
        self.messages.extend(messages);
        Ok(())
    }

    fn invocation_retained_bytes(&mut self, scope: &InvocationScope, bytes: usize) {
        self.retained_receipts.push((*scope, bytes));
    }
    fn begin_public_call(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        _: blueprint_definition::ImportId,
        _: RuntimeHandle,
        _: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        assert_eq!(self.retained_receipts.last().map(|v| v.0), Some(*scope));
        self.tasks += 1;
        self.calls.push(call.clone());
        Ok(HostTaskHandle {
            instance: scope.instance,
            task: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        })
    }

    fn safe_point_required(&self) -> bool {
        self.safe_point
    }
    fn variable_get(&mut self, _: &InvocationScope, id: VariableId) -> Result<Value, String> {
        self.variables
            .get(&id)
            .cloned()
            .ok_or("missing variable".into())
    }
    fn variable_set(
        &mut self,
        _: &InvocationScope,
        id: VariableId,
        value: Value,
    ) -> Result<(), String> {
        self.variables.insert(id, value);
        self.epoch += 1;
        Ok(())
    }
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
    }
    fn state_epoch(&self, _: &InvocationScope) -> u64 {
        self.epoch
    }
    fn binding_get(
        &mut self,
        scope: &InvocationScope,
        _: blueprint_definition::BindingId,
    ) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Object(RuntimeObjectHandle {
            owner: scope.owner,
            kind: ObjectKind::EffectEmitter,
            object: scope.instance.instance.into_raw(),
            generation: 1,
        })))
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        self.specs
            .iter()
            .find(|spec| spec.operation == operation)
            .cloned()
    }
    fn query(
        &mut self,
        _: &InvocationScope,
        call: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        self.queries += 1;
        self.calls.push(call.clone());
        Ok(BTreeMap::from([
            ("left".into(), Value::Int(1)),
            ("right".into(), Value::Int(2)),
        ]))
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        self.commands += 1;
        self.safe_point |= self.boundary_after_command;
        if self.install_after_command {
            self.last_install = Some(DebugInstallIdentity {
                scope: *scope,
                call: call.clone(),
                ticket: None,
            });
        }
        self.epoch += 1;
        self.calls.push(call.clone());
        if self
            .specs
            .iter()
            .any(|spec| spec.operation == operation && spec.outputs.is_empty())
        {
            return Ok(HostValues::new());
        }
        Ok(BTreeMap::from([
            ("left".into(), Value::Int(1)),
            ("right".into(), Value::Int(2)),
        ]))
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        assert_eq!(self.retained_receipts.last().map(|v| v.0), Some(*scope));
        self.tasks += 1;
        self.calls.push(call.clone());
        Ok(HostTaskHandle {
            instance: scope.instance,
            task: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        })
    }
    fn cancel_task(&mut self, _: &InvocationScope, _: HostTaskHandle) {
        self.cancelled += 1;
    }
    fn emit_event(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: EventId,
        _: InstanceHandle,
        _: NamedValues,
    ) -> Result<(), String> {
        Ok(())
    }
}
fn scope() -> InvocationScope {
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
fn program(graph: Graph, entry: &str, outputs: Vec<EntryPort>) -> (CompiledProgram, EntryKey) {
    let mut ids = cell_id::SystemIdGenerator;
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate::<DefinitionId>(),
    };
    let graph_id = ids.generate::<GraphId>();
    let key = EntryKey::Handler(ids.generate::<HandlerId>());
    let mut p = CompiledProgram::new(owner);
    p.graphs.insert(graph_id, Arc::new(graph));
    p.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: entry.into(),
            inputs: Vec::new(),
            outputs,
        },
    );
    (p, key)
}
fn complete(vm: &mut ProgramInvocation, host: &mut dyn Host, slice: u32) -> InvocationState {
    for _ in 0..20000 {
        let step = vm.step(host, slice);
        if !matches!(
            step.state,
            InvocationState::Yielded | InvocationState::Ready
        ) {
            return step.state;
        }
    }
    panic!("VM failed to reach a terminal/suspended state")
}
fn constant(g: &mut Graph, id: &str, value: Value) {
    g.add_node(Node::new(id, NodeKind::Const { value }));
}
fn double_spec(operation: HostOperation) -> HostOperationSpec {
    HostOperationSpec {
        operation,
        version: 1,
        kind: operation.kind(),
        inputs: Vec::new(),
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
fn cached_and_effect_text_inputs_reserve_payload_before_copying() {
    let payload_bytes = 32 * 1024;
    for from_effect in [false, true] {
        let mut graph = Graph::new();
        graph.add_node(Node::new("entry", NodeKind::BeginPlay));
        graph.add_node(Node::new("branch", NodeKind::Branch));
        graph.add_node(Node::new("compare", NodeKind::Equal));
        constant(&mut graph, "text", Value::Str("a".repeat(payload_bytes)));
        let source = if from_effect {
            graph.add_node(Node::new("log", NodeKind::ConsoleLog { prefix: None }));
            graph.connect("text", "out", "log", "in").unwrap();
            graph.connect_execution("entry", "then", "log").unwrap();
            "log"
        } else {
            "entry"
        };
        graph.connect_execution(source, "then", "branch").unwrap();
        graph
            .connect("compare", "out", "branch", "condition")
            .unwrap();
        let source = if from_effect { "log" } else { "text" };
        graph.connect(source, "out", "compare", "lhs").unwrap();
        graph.connect(source, "out", "compare", "rhs").unwrap();
        let (program, key) = program(graph, "entry", vec![]);
        let mut vm = ProgramInvocation::new_prepared_legacy(
            PreparedProgram::prepare(Arc::new(program)).unwrap(),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut host = FakeHost::default();
        // The cache case first computes one input normally, then copies the same output.
        let input_index = usize::from(!from_effect);
        let ready_to_copy = |vm: &ProgramInvocation| {
            let frame = vm.frames.last().unwrap();
            frame.result.is_none()
                && frame.eval.last().is_some_and(|eval| {
                    eval.node.id == "compare" && eval.index == input_index && eval.waiting.is_none()
                })
        };
        for _ in 0..64 {
            if ready_to_copy(&vm) {
                break;
            }
            assert_eq!(vm.step(&mut host, 1).state, InvocationState::Yielded);
        }
        assert!(ready_to_copy(&vm));
        vm.budget
            .retain(vm.budget.remaining_bytes() - (payload_bytes - 1))
            .unwrap();
        assert!(matches!(
            vm.step(&mut host, 1).state,
            InvocationState::Faulted(message) if message == "execution retained data budget exhausted"
        ));
        assert_eq!(
            vm.frames.last().unwrap().eval.last().unwrap().inputs.len(),
            input_index
        );
    }
}

#[test]
fn flow_only_effect_is_executed_once_and_both_outputs_reused() {
    let variable = cell_id::SystemIdGenerator.generate();
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "effect",
        NodeKind::HostCommand {
            operation: HostOperation::RuntimeLog,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]),
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    g.connect("effect", "left", "add", "lhs").unwrap();
    g.connect("effect", "right", "add", "rhs").unwrap();
    g.connect("add", "sum", "set", "value").unwrap();
    g.connect_execution("entry", "then", "effect").unwrap();
    g.connect_execution("effect", "then", "set").unwrap();
    let (p, key) = program(g, "entry", vec![]);
    let mut p = p;
    let spec = double_spec(HostOperation::RuntimeLog);
    p.required_specs.push(spec.clone());
    let mut host = FakeHost {
        specs: vec![spec],
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.commands, 1);
    assert_eq!(host.variables[&variable], Value::Int(3));
}
#[test]
fn unevaluated_effect_data_is_rejected_without_firing_it() {
    let mut g = Graph::new();
    g.add_node(Node::new(
        "effect",
        NodeKind::HostCommand {
            operation: HostOperation::RuntimeLog,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([("left".into(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new(
        "out",
        NodeKind::Output {
            name: "result".into(),
            expected: ValueType::Int,
        },
    ));
    g.connect("effect", "left", "out", "in").unwrap();
    let (p, key) = program(g, "out", vec![]);
    let mut host = FakeHost::default();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 8),
        InvocationState::Faulted(_)
    ));
    assert_eq!(host.commands, 0);
}
#[test]
fn legal_flow_loop_reads_variables_after_writes_and_runs_beyond_nodes_times_two() {
    let variable = cell_id::SystemIdGenerator.generate();
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "get",
        NodeKind::GetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    constant(&mut g, "one", Value::Int(1));
    constant(&mut g, "limit", Value::Int(50));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("less", NodeKind::Less));
    g.add_node(Node::new("branch", NodeKind::Branch));
    for (a, b, c, d) in [
        ("get", "out", "add", "lhs"),
        ("one", "out", "add", "rhs"),
        ("add", "sum", "set", "value"),
        ("get", "out", "less", "lhs"),
        ("limit", "out", "less", "rhs"),
        ("less", "out", "branch", "condition"),
    ] {
        g.connect(a, b, c, d).unwrap();
    }
    g.connect_execution("entry", "then", "set").unwrap();
    g.connect_execution("set", "then", "branch").unwrap();
    g.connect_execution("branch", "true", "set").unwrap();
    let (p, key) = program(g, "entry", vec![]);
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Int(0));
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 7),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.variables[&variable], Value::Int(50));
    assert!(vm.steps_used() > 100);
}
#[test]
fn large_pure_chain_yields_without_recursive_data_stack_or_restarting() {
    let mut g = Graph::new();
    constant(&mut g, "base", Value::Int(0));
    constant(&mut g, "one", Value::Int(1));
    let mut previous = "base".to_string();
    for index in 0..2000 {
        let id = format!("add{index}");
        g.add_node(Node::new(&id, NodeKind::Add));
        g.connect(&previous, "out", &id, "lhs")
            .or_else(|_| g.connect(&previous, "sum", &id, "lhs"))
            .unwrap();
        g.connect("one", "out", &id, "rhs").unwrap();
        previous = id;
    }
    g.add_node(Node::new(
        "out",
        NodeKind::Output {
            name: "result".into(),
            expected: ValueType::Int,
        },
    ));
    g.connect(&previous, "sum", "out", "in").unwrap();
    let port = cell_id::SystemIdGenerator.generate();
    let (p, key) = program(
        g,
        "out",
        vec![EntryPort {
            id: port,
            name: "result".into(),
            ty: ValueType::Int,
        }],
    );
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert_eq!(vm.step(&mut host, 2).state, InvocationState::Yielded);
    let result = complete(&mut vm, &mut host, 17);
    assert_eq!(
        result,
        InvocationState::Completed(BTreeMap::from([(port, Value::Int(2000))]))
    );
    assert!(vm.steps_used() > 2000);
}
#[test]
fn delay_resume_preserves_budget_and_cancel_discards_late_results() {
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    constant(&mut g, "duration", Value::Float(1.));
    g.add_node(Node::new("delay", NodeKind::Delay));
    g.connect("duration", "out", "delay", "duration").unwrap();
    g.connect_execution("entry", "then", "delay").unwrap();
    let (p, key) = program(g, "entry", vec![]);
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(
        complete(&mut vm, &mut host, 16),
        InvocationState::Suspended(Suspension::Delay(_))
    ));
    let before = vm.steps_used();
    vm.resume(ResumePayload::DelayElapsed).unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 4),
        InvocationState::Completed(_)
    ));
    assert!(vm.steps_used() > before);
    assert!(vm.resume(ResumePayload::DelayElapsed).is_err());
    vm.cancel(&mut host);
    assert_eq!(vm.state(), &InvocationState::Cancelled);
}
#[test]
fn typed_wait_resume_matches_event_scope_and_port_and_does_not_reconsume() {
    let event = cell_id::SystemIdGenerator.generate();
    let port: PortId = cell_id::SystemIdGenerator.generate();
    let variable = cell_id::SystemIdGenerator.generate();
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "wait",
        NodeKind::WaitEvent {
            event,
            outputs: BTreeMap::from([(port.to_string(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    g.connect("wait", &port.to_string(), "set", "value")
        .unwrap();
    g.connect_execution("entry", "then", "wait").unwrap();
    g.connect_execution("wait", "completed", "set").unwrap();
    let (mut p, key) = program(g, "entry", vec![]);
    p.event_schemas.insert(
        event,
        vec![EntryPort {
            id: port,
            name: "value".into(),
            ty: ValueType::Int,
        }],
    );
    let scope = scope();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope,
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(
        complete(&mut vm, &mut host, 16),
        InvocationState::Suspended(_)
    ));
    let mut wrong = scope.instance;
    wrong.generation += 1;
    assert!(
        vm.resume(ResumePayload::Event {
            event,
            target: wrong,
            values: BTreeMap::from([(port, Value::Int(5))])
        })
        .is_err()
    );
    vm.resume(ResumePayload::Event {
        event,
        target: scope.instance,
        values: BTreeMap::from([(port, Value::Int(5))]),
    })
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 16),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.variables[&variable], Value::Int(5));
}

#[test]
fn host_task_resume_is_frozen_single_call_and_generation_checked() {
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "task",
        NodeKind::HostTask {
            operation: HostOperation::UiCreate,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]),
        },
    ));
    g.connect_execution("entry", "then", "task").unwrap();
    let ports = vec![
        EntryPort {
            id: cell_id::SystemIdGenerator.generate(),
            name: "left".into(),
            ty: ValueType::Int,
        },
        EntryPort {
            id: cell_id::SystemIdGenerator.generate(),
            name: "right".into(),
            ty: ValueType::Int,
        },
    ];
    let (mut p, key) = program(g, "entry", ports.clone());
    let spec = double_spec(HostOperation::UiCreate);
    p.required_specs.push(spec.clone());
    let mut host = FakeHost {
        specs: vec![spec],
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let InvocationState::Suspended(Suspension::HostTask { ticket }) =
        complete(&mut vm, &mut host, 8)
    else {
        panic!("task was not suspended")
    };
    let mut wrong = ticket;
    wrong.generation += 1;
    assert!(
        vm.resume(ResumePayload::HostTask {
            ticket: wrong,
            result: Ok(BTreeMap::from([
                ("left".into(), Value::Int(4)),
                ("right".into(), Value::Int(5))
            ]))
        })
        .is_err()
    );
    vm.resume(ResumePayload::HostTask {
        ticket,
        result: Ok(BTreeMap::from([
            ("left".into(), Value::Int(4)),
            ("right".into(), Value::Int(5)),
        ])),
    })
    .unwrap();
    assert_eq!(
        complete(&mut vm, &mut host, 8),
        InvocationState::Completed(BTreeMap::from([
            (ports[0].id, Value::Int(4)),
            (ports[1].id, Value::Int(5))
        ]))
    );
    assert_eq!(host.tasks, 1);
}
#[test]
fn function_can_yield_but_cannot_suspend_or_start_host_task() {
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    g.add_node(Node::new("yield", NodeKind::Yield));
    constant(&mut g, "duration", Value::Float(0.));
    g.add_node(Node::new("delay", NodeKind::Delay));
    g.connect("duration", "out", "delay", "duration").unwrap();
    g.connect_execution("entry", "then", "yield").unwrap();
    g.connect_execution("yield", "then", "delay").unwrap();
    let (mut p, handler) = program(g, "entry", vec![]);
    let entry = p.entries.remove(&handler).unwrap();
    let key = EntryKey::Function(cell_id::SystemIdGenerator.generate());
    p.entries.insert(key, entry);
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert_eq!(vm.step(&mut host, 32).state, InvocationState::Yielded);
    assert!(
        matches!(complete(&mut vm,&mut host,32),InvocationState::Faulted(message) if message.contains("function cannot suspend"))
    );
    assert_eq!(host.tasks, 0);
}
#[test]
fn call_frames_preserve_stable_ports_outputs_and_budget() {
    let port: PortId = cell_id::SystemIdGenerator.generate();
    let export = cell_id::SystemIdGenerator.generate();
    let mut child = Graph::new();
    child.add_node(Node::new(
        "arg",
        NodeKind::Input {
            name: port.to_string(),
            ty: ValueType::Int,
        },
    ));
    child.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(port.to_string(), ValueType::Int)]),
        },
    ));
    child
        .connect("arg", "out", "return", &port.to_string())
        .unwrap();
    let mut parent = Graph::new();
    parent.add_node(Node::new("entry", NodeKind::BeginPlay));
    constant(&mut parent, "value", Value::Int(23));
    parent.add_node(Node::new(
        "call",
        NodeKind::CallFunction {
            purity: Default::default(),
            export,
            inputs: BTreeMap::from([(port.to_string(), ValueType::Int)]),
            outputs: BTreeMap::from([(port.to_string(), ValueType::Int)]),
        },
    ));
    parent
        .connect("value", "out", "call", &port.to_string())
        .unwrap();
    parent.connect_execution("entry", "then", "call").unwrap();
    let (mut program, key) = program(
        parent,
        "entry",
        vec![EntryPort {
            id: port,
            name: port.to_string(),
            ty: ValueType::Int,
        }],
    );
    let child_id = cell_id::SystemIdGenerator.generate();
    program.graphs.insert(child_id, Arc::new(child));
    program.entries.insert(
        EntryKey::Function(export),
        CompiledEntry {
            graph: child_id,
            node: "return".into(),
            inputs: vec![EntryPort {
                id: port,
                name: "arg".into(),
                ty: ValueType::Int,
            }],
            outputs: vec![EntryPort {
                id: port,
                name: "arg".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert_eq!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(BTreeMap::from([(port, Value::Int(23))]))
    );
    // 父图（BeginPlay + Const + CallFunction）与子图（Input + Return）共 5 个逻辑节点。
    assert!(vm.steps_used() >= 5);
}
#[test]
fn retained_and_single_value_limits_fail_before_publishing() {
    let mut g = Graph::new();
    constant(&mut g, "big", Value::Str("x".repeat(200)));
    let (p, key) = program(g, "big", vec![]);
    let limits = ExecutionLimits {
        value_bytes: 100,
        ..Default::default()
    };
    let mut vm =
        ProgramInvocation::new(Arc::new(p), key, scope(), NamedValues::new(), limits).unwrap();
    assert!(matches!(
        complete(&mut vm, &mut FakeHost::default(), 4),
        InvocationState::Faulted(_)
    ));
}

#[test]
fn infinite_flow_consumes_shared_total_budget_instead_of_node_count_heuristic() {
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    g.add_node(Node::new("repeat", NodeKind::Yield));
    g.connect_execution("entry", "then", "repeat").unwrap();
    g.connect_execution("repeat", "then", "repeat").unwrap();
    let (p, key) = program(g, "entry", vec![]);
    let limits = ExecutionLimits {
        steps: 40,
        ..Default::default()
    };
    let mut vm =
        ProgramInvocation::new(Arc::new(p), key, scope(), NamedValues::new(), limits).unwrap();
    assert!(
        matches!(complete(&mut vm,&mut FakeHost::default(),10),InvocationState::Faulted(message) if message.contains("step budget"))
    );
    assert_eq!(vm.steps_used(), 40);
}
#[test]
fn old_object_strings_never_become_runtime_handles_or_resources() {
    let legacy = Value::Object("bpowner:not-a-live-object".into());
    assert!(legacy.cast_to(&ValueType::Handle).is_none());
    assert!(legacy.cast_to(&ValueType::Resource).is_none());
    let handle = Value::Handle(RuntimeHandle::Instance(scope().instance));
    assert_eq!(handle.cast_to(&ValueType::Object), Some(handle));
}
#[test]
fn typed_catalog_is_complete_versioned_and_transform_units_are_explicit() {
    let catalog = builtin_operation_specs();
    assert_eq!(catalog.len(), HostOperation::ALL.len());
    for spec in &catalog {
        spec.validate().unwrap();
        assert_eq!(spec.version, 1);
    }
    let transform = catalog
        .iter()
        .find(|spec| spec.operation == HostOperation::SceneSetTransform)
        .unwrap();
    assert!(
        transform
            .inputs
            .iter()
            .any(|port| port.name == "rotation_euler_degrees")
    );
    assert!(!transform.inputs.iter().any(|port| port.name == "rotation"));
}
#[test]
fn malformed_scope_and_source_map_are_rejected_before_any_effect() {
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    let (mut p, key) = program(g, "entry", vec![]);
    let graph = *p.graphs.keys().next().unwrap();
    let mut foreign = p.owner;
    foreign.resource = cell_id::SystemIdGenerator.next_raw();
    p.sources.nodes.insert(
        (graph, "entry".into()),
        SourceLocation {
            owner: foreign,
            graph,
            node: None,
            pin: None,
            port: None,
        },
    );
    assert!(
        ProgramInvocation::new(
            Arc::new(p),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits::default()
        )
        .is_err()
    );
}

#[test]
fn yielded_input_evaluation_refreshes_after_external_model_epoch_change() {
    let variable = cell_id::SystemIdGenerator.generate();
    let mut g = Graph::new();
    g.add_node(Node::new(
        "get",
        NodeKind::GetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    constant(&mut g, "one", Value::Int(1));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "out",
        NodeKind::Output {
            name: "result".into(),
            expected: ValueType::Int,
        },
    ));
    g.connect("get", "out", "add", "lhs").unwrap();
    g.connect("one", "out", "add", "rhs").unwrap();
    g.connect("add", "sum", "out", "in").unwrap();
    let port = cell_id::SystemIdGenerator.generate();
    let (p, key) = program(
        g,
        "out",
        vec![EntryPort {
            id: port,
            name: "result".into(),
            ty: ValueType::Int,
        }],
    );
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Int(1));
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert_eq!(vm.step(&mut host, 6).state, InvocationState::Yielded);
    host.variables.insert(variable, Value::Int(10));
    host.epoch += 1;
    assert_eq!(
        complete(&mut vm, &mut host, 2),
        InvocationState::Completed(BTreeMap::from([(port, Value::Int(11))]))
    );
}

#[test]
fn nullable_reference_variable_defaults_preserve_none_and_accept_typed_overrides() {
    let mut ids = cell_id::SystemIdGenerator;
    let resource = Value::Resource(FrozenResourceRef {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.next_raw(),
        },
    });
    for (ty, override_value) in [
        (
            ValueType::Handle,
            Value::Handle(RuntimeHandle::Instance(scope().instance)),
        ),
        (ValueType::Resource, resource),
    ] {
        assert!(ty.can_cast_from(&ValueType::None));
        assert_eq!(Value::None.cast_to(&ty), Some(Value::None));
        for value in [Value::Str("uuid".into()), Value::Object("uuid".into())] {
            assert!(value.cast_to(&ty).is_none());
            assert!(!ty.can_cast_from(&value.value_type()));
        }
        let variable = ids.generate();
        let port = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new(
            "read",
            NodeKind::GetVariable {
                variable,
                ty: ty.clone(),
            },
        ));
        let (mut p, key) = program(
            g,
            "read",
            vec![EntryPort {
                id: port,
                name: "out".into(),
                ty: ty.clone(),
            }],
        );
        p.variables.insert(variable, (ty, Value::None));
        p.validate().unwrap();
        let program = Arc::new(p);
        let mut host = FakeHost::default();
        host.variables.insert(variable, Value::None);
        let mut vm = ProgramInvocation::new(
            program.clone(),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        assert_eq!(
            complete(&mut vm, &mut host, 1),
            InvocationState::Completed(BTreeMap::from([(port, Value::None)]))
        );
        host.variables.insert(variable, override_value.clone());
        host.epoch += 1;
        let mut vm = ProgramInvocation::new(
            program.clone(),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        assert_eq!(
            complete(&mut vm, &mut host, 1),
            InvocationState::Completed(BTreeMap::from([(port, override_value)]))
        );
        assert_eq!(program.variables[&variable].1, Value::None);
    }
}

#[test]
fn null_host_references_are_rejected_before_dispatch_even_without_object_category() {
    let specs = builtin_operation_specs();
    for operation in [
        HostOperation::UiCreate,
        HostOperation::UiClose,
        HostOperation::UiMount,
    ] {
        let spec = specs
            .iter()
            .find(|s| s.operation == operation)
            .unwrap()
            .clone();
        let inputs = spec
            .inputs
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect();
        let outputs = spec
            .outputs
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect();
        let kind = if spec.kind == HostOperationKind::Task {
            NodeKind::HostTask {
                operation,
                inputs,
                outputs,
            }
        } else {
            NodeKind::HostCommand {
                operation,
                inputs,
                outputs,
            }
        };
        let mut g = Graph::new();
        g.add_node(Node::new("entry", NodeKind::BeginPlay));
        g.add_node(Node::new("call", kind));
        for parameter in &spec.inputs {
            let id = format!("argument_{}", parameter.name);
            constant(
                &mut g,
                &id,
                if parameter.ty == ValueType::Name {
                    Value::Name("main".into())
                } else {
                    Value::None
                },
            );
            g.connect(&id, "out", "call", &parameter.name).unwrap();
        }
        g.connect_execution("entry", "then", "call").unwrap();
        let (mut p, key) = program(g, "entry", vec![]);
        p.required_specs = vec![spec.clone()];
        let mut host = FakeHost {
            specs: vec![spec],
            ..Default::default()
        };
        let mut vm = ProgramInvocation::new(
            Arc::new(p),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let state = complete(&mut vm, &mut host, 1);
        assert!(
            matches!(state,InvocationState::Faulted(ref message) if message.contains("non-null typed handle/resource")),
            "{operation:?}: {state:?}"
        );
        assert_eq!((host.queries, host.commands, host.tasks), (0, 0, 0));
    }
}

#[test]
fn host_object_category_diagnostic_only_reports_parameter_and_handle_metadata() {
    let scope = scope();
    let object = RuntimeObjectHandle {
        owner: scope.owner,
        kind: ObjectKind::Component,
        object: cell_id::SystemIdGenerator.next_raw(),
        generation: 1,
    };
    let schema = [HostParameter {
        name: "target".into(),
        ty: ValueType::Handle,
        object_kind: Some(ObjectKind::UiWidget),
    }];
    for (handle, actual) in [
        (RuntimeHandle::Object(object), "Object(Component)"),
        (RuntimeHandle::Owner(scope.owner), "Owner"),
        (RuntimeHandle::Instance(scope.instance), "Instance"),
        (
            RuntimeHandle::HostTask(HostTaskHandle {
                instance: scope.instance,
                task: cell_id::SystemIdGenerator.generate(),
                generation: 1,
            }),
            "HostTask",
        ),
        (
            RuntimeHandle::PublicSlot(RuntimePublicSlotHandle {
                owner: scope.owner,
                resource: FrozenResourceRef {
                    project: cell_id::SystemIdGenerator.next_raw(),
                    resource: cell_id::SystemIdGenerator.next_raw(),
                    kind: ResourceKind::Ui,
                    version: ResourceVersion::Published {
                        revision: cell_id::SystemIdGenerator.next_raw(),
                    },
                },
                slot: cell_id::SystemIdGenerator.next_raw(),
                generation: 1,
            }),
            "PublicSlot",
        ),
    ] {
        let error = validate_parameters(
            &BTreeMap::from([("target".into(), Value::Handle(handle))]),
            &schema,
            1024,
        )
        .unwrap_err();
        assert_eq!(
            error,
            format!(
                "host object handle has the wrong declared category; parameter=target; expected=Object(UiWidget); actual={actual}"
            )
        );
        assert!(!error.contains(&object.object.to_string()));
        assert!(!error.contains(&scope.owner.owner.to_string()));
        assert!(!error.contains(&scope.instance.instance.to_string()));
    }
    assert!(
        validate_parameters(
            &BTreeMap::from([(
                "target".into(),
                Value::Handle(RuntimeHandle::Object(RuntimeObjectHandle {
                    kind: ObjectKind::UiWidget,
                    ..object
                }))
            )]),
            &schema,
            1024,
        )
        .is_ok()
    );
}

#[test]
fn host_object_category_diagnostic_locates_host_call_without_argument_text() {
    let spec = builtin_operation_specs()
        .into_iter()
        .find(|spec| spec.operation == HostOperation::UiSetText)
        .unwrap();
    let scope = scope();
    let mut graph = Graph::new();
    graph.add_node(Node::new("entry", NodeKind::BeginPlay));
    constant(
        &mut graph,
        "target",
        Value::Handle(RuntimeHandle::Object(RuntimeObjectHandle {
            owner: scope.owner,
            kind: ObjectKind::Entity,
            object: cell_id::SystemIdGenerator.next_raw(),
            generation: 1,
        })),
    );
    constant(
        &mut graph,
        "private_text",
        Value::Text("private-argument-must-never-appear".into()),
    );
    graph.add_node(Node::new(
        "set_text",
        NodeKind::HostCommand {
            operation: spec.operation,
            inputs: spec
                .inputs
                .iter()
                .map(|port| (port.name.clone(), port.ty.clone()))
                .collect(),
            outputs: Default::default(),
        },
    ));
    graph
        .connect("target", "out", "set_text", "target")
        .unwrap();
    graph
        .connect("private_text", "out", "set_text", "value")
        .unwrap();
    graph
        .connect_execution("entry", "then", "set_text")
        .unwrap();
    let (mut program, entry) = program(graph, "entry", vec![]);
    let graph = *program.graphs.keys().next().unwrap();
    let author_node = cell_id::SystemIdGenerator.generate();
    program.sources.nodes.insert(
        (graph, "set_text".into()),
        SourceLocation {
            owner: program.owner,
            graph,
            node: Some(author_node),
            pin: None,
            port: None,
        },
    );
    program.required_specs.push(spec.clone());
    let mut host = FakeHost {
        specs: vec![spec],
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        entry,
        scope,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let InvocationState::Faulted(error) = complete(&mut vm, &mut host, 1) else {
        panic!("wrong category must fail before dispatch")
    };
    assert!(error.starts_with("host object handle has the wrong declared category; parameter=target; expected=Object(UiWidget); actual=Object(Entity)"));
    assert!(error.contains("operation=ui.set_text; direction=arguments; runtime_node=set_text"));
    assert!(error.contains(&format!("author_node={author_node}")));
    assert!(!error.contains("private-argument-must-never-appear"));
    assert_eq!(host.commands, 0);
    assert_eq!(vm.source_location().unwrap().node, Some(author_node));
}

#[test]
fn host_object_category_task_result_diagnostic_retains_suspended_identity() {
    let spec = HostOperationSpec {
        operation: HostOperation::UiCreate,
        version: 1,
        kind: HostOperationKind::Task,
        inputs: vec![],
        outputs: vec![HostParameter {
            name: "widget".into(),
            ty: ValueType::Handle,
            object_kind: Some(ObjectKind::UiWidget),
        }],
    };
    let mut graph = Graph::new();
    graph.add_node(Node::new("entry", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "create_widget",
        NodeKind::HostTask {
            operation: spec.operation,
            inputs: Default::default(),
            outputs: BTreeMap::from([("widget".into(), ValueType::Handle)]),
        },
    ));
    graph
        .connect_execution("entry", "then", "create_widget")
        .unwrap();
    let (mut program, entry) = program(graph, "entry", vec![]);
    program.required_specs.push(spec.clone());
    let scope = scope();
    let mut host = FakeHost {
        specs: vec![spec],
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        entry,
        scope,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let InvocationState::Suspended(Suspension::HostTask { ticket }) =
        complete(&mut vm, &mut host, 1)
    else {
        panic!("task must suspend")
    };
    let error = vm
        .resume(ResumePayload::HostTask {
            ticket,
            result: Ok(BTreeMap::from([(
                "widget".into(),
                Value::Handle(RuntimeHandle::Owner(scope.owner)),
            )])),
        })
        .unwrap_err();
    assert!(error.starts_with("host object handle has the wrong declared category; parameter=widget; expected=Object(UiWidget); actual=Owner"));
    assert!(error.contains("operation=ui.create; direction=result; runtime_node=create_widget"));
    assert_eq!(
        vm.state(),
        &InvocationState::Suspended(Suspension::HostTask { ticket })
    );
    vm.resume(ResumePayload::HostTask {
        ticket,
        result: Ok(BTreeMap::from([(
            "widget".into(),
            Value::Handle(RuntimeHandle::Object(RuntimeObjectHandle {
                owner: scope.owner,
                kind: ObjectKind::UiWidget,
                object: cell_id::SystemIdGenerator.next_raw(),
                generation: 1,
            })),
        )])),
    })
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.tasks, 1);
}

#[test]
fn host_task_frozen_reference_result_rejects_null_and_can_resume_with_valid_result() {
    let spec = builtin_operation_specs()
        .into_iter()
        .find(|s| s.operation == HostOperation::UiCreate)
        .unwrap();
    let mut ids = cell_id::SystemIdGenerator;
    let resource = Value::Resource(FrozenResourceRef {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.next_raw(),
        },
    });
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    constant(&mut g, "resource", resource);
    g.add_node(Node::new(
        "create",
        NodeKind::HostTask {
            operation: spec.operation,
            inputs: spec
                .inputs
                .iter()
                .map(|p| (p.name.clone(), p.ty.clone()))
                .collect(),
            outputs: spec
                .outputs
                .iter()
                .map(|p| (p.name.clone(), p.ty.clone()))
                .collect(),
        },
    ));
    g.connect("resource", "out", "create", "resource").unwrap();
    g.connect_execution("entry", "then", "create").unwrap();
    let (mut p, key) = program(g, "entry", vec![]);
    p.required_specs = vec![spec.clone()];
    let scope = scope();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope,
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost {
        specs: vec![spec],
        ..Default::default()
    };
    let InvocationState::Suspended(Suspension::HostTask { ticket }) =
        complete(&mut vm, &mut host, 1)
    else {
        panic!("HostTask did not suspend")
    };
    assert!(
        vm.resume(ResumePayload::HostTask {
            ticket,
            result: Ok(BTreeMap::from([("instance".into(), Value::None)]))
        })
        .is_err()
    );
    assert_eq!(
        vm.state(),
        &InvocationState::Suspended(Suspension::HostTask { ticket })
    );
    vm.resume(ResumePayload::HostTask {
        ticket,
        result: Ok(BTreeMap::from([(
            "instance".into(),
            Value::Handle(RuntimeHandle::Instance(scope.instance)),
        )])),
    })
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.tasks, 1);
    for ty in [ValueType::Handle, ValueType::Resource] {
        let schema = [HostParameter {
            name: "result".into(),
            ty,
            object_kind: None,
        }];
        assert!(
            validate_parameters(
                &BTreeMap::from([("result".into(), Value::None)]),
                &schema,
                1024
            )
            .is_err()
        );
    }
}

#[test]
fn synchronous_lifecycle_rejects_actual_async_nodes_before_host_effects() {
    let event = cell_id::SystemIdGenerator.generate();
    let export = cell_id::SystemIdGenerator.generate();
    let task_spec = double_spec(HostOperation::UiCreate);
    for kind in [
        NodeKind::Yield,
        NodeKind::Delay,
        NodeKind::Timeline(Arc::new(blueprint_definition::TimelineDefinition::default())),
        NodeKind::WaitEvent {
            event,
            outputs: BTreeMap::new(),
        },
        NodeKind::HostTask {
            operation: task_spec.operation,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]),
        },
        NodeKind::CallTask {
            export,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        },
    ] {
        let mut g = Graph::new();
        g.add_node(Node::new("entry", NodeKind::BeginPlay));
        g.add_node(Node::new("forbidden", kind));
        g.connect_execution("entry", "then", "forbidden").unwrap();
        let (mut p, key) = program(g, "entry", vec![]);
        p.required_specs = vec![task_spec.clone()];
        let source = SourceLocation {
            owner: p.owner,
            graph: *p.graphs.keys().next().unwrap(),
            node: None,
            pin: None,
            port: None,
        };
        p.sources
            .nodes
            .insert((source.graph, "forbidden".into()), source.clone());
        let mut host = FakeHost {
            specs: vec![task_spec.clone()],
            ..Default::default()
        };
        let mut vm = ProgramInvocation::new_synchronous(
            Arc::new(p),
            key,
            scope(),
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        assert!(
            matches!(complete(&mut vm,&mut host,1000),InvocationState::Faulted(ref s) if s.contains("synchronous lifecycle"))
        );
        assert_eq!((host.queries, host.commands, host.tasks), (0, 0, 0));
        assert_eq!(vm.source_location(), Some(source));
    }
    // Unreachable async nodes in a shared graph must not reject a synchronous entry.
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    g.add_node(Node::new("unused", NodeKind::Yield));
    let (p, key) = program(g, "entry", vec![]);
    let mut vm = ProgramInvocation::new_synchronous(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut FakeHost::default(), 1000),
        InvocationState::Completed(_)
    ));
}

#[test]
fn structural_host_command_yields_after_receipt_and_waits_without_replaying_effect() {
    let spec = double_spec(HostOperation::RuntimeLog);
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    for name in ["first", "second"] {
        g.add_node(Node::new(
            name,
            NodeKind::HostCommand {
                operation: spec.operation,
                inputs: BTreeMap::new(),
                outputs: BTreeMap::from([
                    ("left".into(), ValueType::Int),
                    ("right".into(), ValueType::Int),
                ]),
            },
        ));
    }
    g.connect_execution("entry", "then", "first").unwrap();
    g.connect_execution("first", "then", "second").unwrap();
    let (mut p, key) = program(g, "entry", vec![]);
    p.required_specs = vec![spec.clone()];
    let mut host = FakeHost {
        specs: vec![spec],
        boundary_after_command: true,
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert_eq!(vm.step(&mut host, 1000).state, InvocationState::Yielded);
    assert_eq!(host.commands, 1);
    let used = vm.steps_used();
    let waiting = vm.step(&mut host, 1000);
    assert_eq!(waiting.state, InvocationState::Yielded);
    assert_eq!(waiting.steps_consumed, 0);
    assert_eq!(vm.steps_used(), used);
    assert_eq!(host.commands, 1);
    host.safe_point = false;
    assert_eq!(vm.step(&mut host, 1000).state, InvocationState::Yielded);
    assert_eq!(host.commands, 2);
    host.safe_point = false;
    assert!(matches!(
        vm.step(&mut host, 1000).state,
        InvocationState::Completed(_)
    ));
    assert_eq!(host.commands, 2);
    assert_eq!(host.calls[0].node, "first");
    assert_eq!(host.calls[1].node, "second");
}

#[test]
fn public_service_receives_current_charged_bytes_before_dispatch() {
    use blueprint_definition::{
        ImportId, InterfaceKind, PublicInterfaceSignature, QualifiedInterface,
    };
    let import: ImportId = cell_id::SystemIdGenerator.generate();
    let mut g = Graph::new();
    g.add_node(Node::new("entry", NodeKind::BeginPlay));
    g.add_node(Node::new("self", NodeKind::SelfValue));
    g.add_node(Node::new(
        "service",
        NodeKind::PublicCall {
            import,
            inputs: [("target".into(), ValueType::Handle)].into(),
            outputs: BTreeMap::new(),
        },
    ));
    g.connect("self", "out", "service", "target").unwrap();
    g.connect_execution("entry", "then", "service").unwrap();
    let (mut p, key) = program(g, "entry", vec![]);
    let signature = PublicInterfaceSignature {
        required_library_types: Default::default(),
        declaration_source: None,
        required_types: vec![],
        required_import_types: vec![],
        qualified: QualifiedInterface {
            project: p.owner.project,
            owner_asset: cell_id::SystemIdGenerator.next_raw(),
            definition: cell_id::SystemIdGenerator.generate(),
            export: cell_id::SystemIdGenerator.generate(),
        },
        kind: InterfaceKind::Command,
        inputs: vec![],
        outputs: vec![],
    };
    p.imports.insert(
        import,
        CompiledInterfaceImport {
            resource: FrozenResourceRef {
                project: p.owner.project,
                resource: signature.qualified.owner_asset,
                kind: ResourceKind::Blueprint,
                version: ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 0,
                    fingerprint: [1; 32],
                },
            },
            signature,
        },
    );
    let scope = scope();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope,
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(
        complete(&mut vm, &mut host, 32),
        InvocationState::Suspended(Suspension::HostTask { .. })
    ));
    assert_eq!(host.tasks, 1);
    assert_eq!(host.retained_receipts, vec![(scope, vm.retained_bytes())]);
    assert!(vm.retained_bytes() > 0);
}

fn runtime_print_graph() -> Graph {
    let mut graph = Graph::new();
    graph.add_node(Node::new("entry", NodeKind::BeginPlay));
    graph.add_node(Node::new("print", NodeKind::PrintString));
    for (pin, value) in [
        ("in", Value::Str("synthetic runtime output".into())),
        ("print_to_screen", Value::Bool(true)),
        ("print_to_log", Value::Bool(true)),
        ("text_color", Value::Color([0.2, 0.3, 0.4, 1.])),
        ("duration", Value::Float(3.)),
        ("key", Value::Name("status".into())),
    ] {
        let id = format!("print_{pin}");
        constant(&mut graph, &id, value);
        graph.connect(&id, "out", "print", pin).unwrap();
    }
    graph.connect_execution("entry", "then", "print").unwrap();
    graph
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn runtime_messages_reserve_all_output_copies_before_publication() {
    let mut console = Graph::new();
    console.add_node(Node::new("entry", NodeKind::BeginPlay));
    constant(&mut console, "value", Value::Str("console output".into()));
    console.add_node(Node::new("log", NodeKind::ConsoleLog { prefix: None }));
    console.connect("value", "out", "log", "in").unwrap();
    console.connect_execution("entry", "then", "log").unwrap();

    for (graph, count) in [(runtime_print_graph(), 2), (console, 1)] {
        let (program, key) = program(graph, "entry", vec![]);
        let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();
        let start = |retained_bytes| {
            ProgramInvocation::new_prepared(
                prepared.clone(),
                key,
                scope(),
                NamedValues::new(),
                ExecutionLimits {
                    retained_bytes,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let mut reference = start(ExecutionLimits::default().retained_bytes);
        let mut host = FakeHost::default();
        assert!(matches!(
            complete(&mut reference, &mut host, 32),
            InvocationState::Completed(_)
        ));
        let limit = reference.retained_bytes();

        let mut limited = start(limit - 1);
        let mut host = FakeHost::default();
        assert_eq!(
            complete(&mut limited, &mut host, 32),
            InvocationState::Faulted("execution retained data budget exhausted".into())
        );
        assert!(host.messages.is_empty());
        assert!(host.retained_receipts.is_empty());

        let mut exact = start(limit);
        assert!(matches!(
            complete(&mut exact, &mut host, 32),
            InvocationState::Completed(_)
        ));
        assert_eq!(host.messages.len(), count);
        assert_eq!(host.retained_receipts, vec![(exact.scope, limit)]);
    }
}

#[test]
fn runtime_print_messages_deliver_before_wait_with_original_fields_and_never_repeat_on_resume() {
    let mut graph = runtime_print_graph();
    constant(&mut graph, "duration", Value::Float(0.5));
    graph.add_node(Node::new("wait", NodeKind::Delay));
    graph
        .connect("duration", "out", "wait", "duration")
        .unwrap();
    graph.connect_execution("print", "then", "wait").unwrap();
    let (mut p, key) = program(graph, "entry", vec![]);
    let graph_id = *p.graphs.keys().next().unwrap();
    let source = SourceLocation {
        owner: p.owner,
        graph: graph_id,
        node: Some(cell_id::SystemIdGenerator.generate()),
        pin: None,
        port: None,
    };
    p.sources
        .nodes
        .insert((graph_id, "print".into()), source.clone());
    let scope = scope();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope,
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(
        complete(&mut vm, &mut host, 32),
        InvocationState::Suspended(Suspension::Delay(_))
    ));
    assert_eq!(host.messages.len(), 2);
    let screen = host
        .messages
        .iter()
        .find(|m| m.channel == RuntimeMessageChannel::Screen)
        .unwrap();
    assert_eq!(screen.text, "synthetic runtime output");
    assert_eq!(screen.color, [0.2, 0.3, 0.4, 1.]);
    assert_eq!(screen.duration, std::time::Duration::from_secs(3));
    assert_eq!(screen.key.as_deref(), Some("status"));
    assert_eq!(screen.source, source);
    assert_eq!(screen.scope, scope);
    assert!(!format!("{screen:?}").contains("synthetic runtime output"));
    vm.resume(ResumePayload::DelayElapsed).unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 32),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.messages.len(), 2);
}
#[test]
fn runtime_print_data_is_reused_twice_without_republishing_and_host_rejection_has_source() {
    let mut graph = runtime_print_graph();
    graph.add_node(Node::new("append", NodeKind::Append));
    graph.connect("print", "out", "append", "a").unwrap();
    graph.connect("print", "out", "append", "b").unwrap();
    let variable = cell_id::SystemIdGenerator.generate();
    graph.add_node(Node::new(
        "out",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Str,
        },
    ));
    graph.connect("append", "out", "out", "value").unwrap();
    graph.connect_execution("print", "then", "out").unwrap();
    let port = cell_id::SystemIdGenerator.generate();
    let (mut p, key) = program(
        graph,
        "entry",
        vec![EntryPort {
            id: port,
            name: "result".into(),
            ty: ValueType::Str,
        }],
    );
    p.variables
        .insert(variable, (ValueType::Str, Value::Str(String::new())));
    let graph_id = *p.graphs.keys().next().unwrap();
    let source = SourceLocation {
        owner: p.owner,
        graph: graph_id,
        node: Some(cell_id::SystemIdGenerator.generate()),
        pin: None,
        port: None,
    };
    p.sources
        .nodes
        .insert((graph_id, "print".into()), source.clone());
    let p = Arc::new(p);
    let mut host = FakeHost::default();
    let mut vm = ProgramInvocation::new(
        p.clone(),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert_eq!(
        complete(&mut vm, &mut host, 32),
        InvocationState::Completed(
            [(
                port,
                Value::Str("synthetic runtime outputsynthetic runtime output".into())
            )]
            .into()
        )
    );
    assert_eq!(host.messages.len(), 2);
    let mut rejected = FakeHost {
        reject_messages: true,
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        p,
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(
        matches!(complete(&mut vm,&mut rejected,32),InvocationState::Faulted(message) if message.contains("budget"))
    );
    assert!(rejected.messages.is_empty());
    assert_eq!(vm.source_location(), Some(source));
}

#[test]
fn runtime_print_survives_local_function_frame_return_and_structural_safe_point() {
    let export = cell_id::SystemIdGenerator.generate();
    let mut parent = Graph::new();
    parent.add_node(Node::new("entry", NodeKind::BeginPlay));
    parent.add_node(Node::new(
        "call",
        NodeKind::CallFunction {
            purity: Default::default(),
            export,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        },
    ));
    parent.add_node(Node::new(
        "boundary",
        NodeKind::HostCommand {
            operation: HostOperation::RuntimeLog,
            inputs: BTreeMap::new(),
            outputs: [
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]
            .into(),
        },
    ));
    parent.connect_execution("entry", "then", "call").unwrap();
    parent
        .connect_execution("call", "then", "boundary")
        .unwrap();
    let (mut p, key) = program(parent, "entry", vec![]);
    let mut child = runtime_print_graph();
    child.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::new(),
        },
    ));
    child.connect_execution("print", "then", "return").unwrap();
    let child_id = cell_id::SystemIdGenerator.generate();
    p.graphs.insert(child_id, Arc::new(child));
    p.entries.insert(
        EntryKey::Function(export),
        CompiledEntry {
            graph: child_id,
            node: "entry".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let spec = double_spec(HostOperation::RuntimeLog);
    p.required_specs.push(spec.clone());
    let mut host = FakeHost {
        specs: vec![spec],
        boundary_after_command: true,
        ..Default::default()
    };
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    for _ in 0..128 {
        vm.step(&mut host, 8);
        if host.safe_point {
            break;
        }
    }
    assert!(host.safe_point);
    assert_eq!(host.messages.len(), 2);
    assert!(host.messages.iter().all(|m| m.source.graph == child_id));
    assert_eq!(vm.state(), &InvocationState::Yielded);
    host.safe_point = false;
    assert!(matches!(
        complete(&mut vm, &mut host, 32),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.messages.len(), 2);
}

#[test]
fn runtime_message_record_budget_stops_repeated_print_without_partial_batch() {
    let mut graph = runtime_print_graph();
    graph.add_node(Node::new("yield", NodeKind::Yield));
    graph.connect_execution("print", "then", "yield").unwrap();
    graph.connect_execution("yield", "then", "print").unwrap();
    let (p, key) = program(graph, "entry", vec![]);
    let mut host = FakeHost::default();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(
        matches!(complete(&mut vm,&mut host,32),InvocationState::Faulted(message) if message.contains("message count budget"))
    );
    assert_eq!(host.messages.len(), 4096);
    assert_eq!(
        host.messages
            .iter()
            .filter(|m| m.channel == RuntimeMessageChannel::Screen)
            .count(),
        2048
    );
    assert_eq!(
        host.messages
            .iter()
            .filter(|m| m.channel == RuntimeMessageChannel::Console)
            .count(),
        2048
    );
}
#[test]
fn runtime_console_log_delivers_prefix_and_returns_data_without_stdout_path() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("entry", NodeKind::BeginPlay));
    constant(&mut graph, "value", Value::Int(7));
    graph.add_node(Node::new(
        "log",
        NodeKind::ConsoleLog {
            prefix: Some("Value: ".into()),
        },
    ));
    graph.connect("value", "out", "log", "in").unwrap();
    graph.connect_execution("entry", "then", "log").unwrap();
    let (p, key) = program(graph, "entry", vec![]);
    let mut host = FakeHost::default();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 32),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.messages.len(), 1);
    assert_eq!(host.messages[0].channel, RuntimeMessageChannel::Console);
    assert_eq!(host.messages[0].text, "Value: 7");
}

#[path = "invocation_debug_tests.rs"]
mod debug_tests;

#[path = "invocation_collection_tests.rs"]
mod collection_tests;

#[path = "invocation_local_tests.rs"]
mod local_tests;

#[path = "invocation_library_tests.rs"]
mod library_tests;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn runtime_bytes_variable_passes_vm_without_scalar_budget_or_body_cast() {
    let scope = scope();
    let issuer = crate::BytesIssuer::new(scope.run, Default::default()).unwrap();
    issuer.register_owner(scope.owner).unwrap();
    let lease = issuer
        .input(scope.owner, &vec![7; 2 * 1024 * 1024])
        .unwrap();
    let variable = cell_id::SystemIdGenerator.generate();
    let output: PortId = cell_id::SystemIdGenerator.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "bytes",
        NodeKind::GetVariable {
            variable,
            ty: ValueType::Bytes,
        },
    ));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(output.to_string(), ValueType::Bytes)]),
        },
    ));
    graph
        .connect("bytes", "out", "return", &output.to_string())
        .unwrap();
    graph.connect_execution("start", "then", "return").unwrap();
    let (mut program, key) = program(
        graph,
        "start",
        vec![EntryPort {
            id: output,
            name: "bytes".into(),
            ty: ValueType::Bytes,
        }],
    );
    program
        .variables
        .insert(variable, (ValueType::Bytes, Value::None));
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Bytes(lease.clone()));
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope,
        NamedValues::new(),
        Default::default(),
    )
    .unwrap();
    let outcome = vm.step(&mut host, 1000);
    let InvocationState::Completed(outputs) = outcome.state else {
        panic!("Bytes VM did not complete: {:?}", outcome.state);
    };
    let result = &outputs[&output];
    assert_eq!(result, &Value::Bytes(lease.clone()));
    assert!(vm.budget.remaining_bytes() > 1024 * 1024);
    assert_eq!(
        vm.budget.remaining_bytes_processing(),
        crate::MAX_BYTES_PROCESSING - 2 * 1024 * 1024
    );
    drop(vm);
    drop(host);
    drop(lease);
    let Value::Bytes(result) = result else {
        panic!("exact Bytes output")
    };
    assert_eq!(issuer.pin(scope.owner, result).unwrap().as_slice()[0], 7);
}
