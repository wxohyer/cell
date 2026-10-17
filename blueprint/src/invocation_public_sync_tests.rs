use super::*;
use crate::{DebugCommand, DebugGranularity, DebugPhase, DebugPolicy, DebugSourceKind};
use blueprint_definition::{ImportId, InterfaceKind, PublicInterfaceSignature, QualifiedInterface};

struct PublicHost {
    inner: FakeHost,
    synchronous: bool,
    synchronous_calls: usize,
    ordinary_calls: usize,
}

impl PublicHost {
    fn new(synchronous: bool) -> Self {
        Self {
            inner: FakeHost::default(),
            synchronous,
            synchronous_calls: 0,
            ordinary_calls: 0,
        }
    }
}

impl Host for PublicHost {
    fn public_call_is_synchronous(
        &self,
        _: &InvocationScope,
        _: ImportId,
        _: RuntimeHandle,
    ) -> Result<bool, String> {
        Ok(self.synchronous)
    }
    fn begin_synchronous_public_call(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        import: ImportId,
        target: RuntimeHandle,
        values: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        assert!(self.synchronous);
        self.synchronous_calls += 1;
        self.inner
            .begin_public_call(scope, call, import, target, values)
    }
    fn begin_public_call(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        import: ImportId,
        target: RuntimeHandle,
        values: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        self.ordinary_calls += 1;
        self.inner
            .begin_public_call(scope, call, import, target, values)
    }
    fn invocation_retained_bytes(&mut self, scope: &InvocationScope, bytes: usize) {
        self.inner.invocation_retained_bytes(scope, bytes);
    }
    fn variable_get(&mut self, scope: &InvocationScope, id: VariableId) -> Result<Value, String> {
        self.inner.variable_get(scope, id)
    }
    fn variable_set(
        &mut self,
        scope: &InvocationScope,
        id: VariableId,
        value: Value,
    ) -> Result<(), String> {
        self.inner.variable_set(scope, id, value)
    }
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        self.inner.self_value(scope)
    }
    fn operation_spec(&self, op: HostOperation) -> Option<HostOperationSpec> {
        self.inner.operation_spec(op)
    }
    fn state_epoch(&self, scope: &InvocationScope) -> u64 {
        self.inner.state_epoch(scope)
    }
    fn query(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        op: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        self.inner.query(scope, call, op, args)
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        op: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        self.inner.command(scope, call, op, args)
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        op: HostOperation,
        args: HostValues,
    ) -> Result<HostTaskHandle, String> {
        self.inner.begin_task(scope, call, op, args)
    }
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

fn public_fixture(function: bool) -> (CompiledProgram, EntryKey) {
    let mut ids = cell_id::SystemIdGenerator;
    let import: ImportId = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("entry", NodeKind::BeginPlay));
    graph.add_node(Node::new("self", NodeKind::SelfValue));
    graph.add_node(Node::new(
        "public",
        NodeKind::PublicCall {
            import,
            inputs: [("target".into(), ValueType::Handle)].into(),
            outputs: BTreeMap::new(),
        },
    ));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::new(),
        },
    ));
    graph.connect("self", "out", "public", "target").unwrap();
    graph.connect_execution("entry", "then", "public").unwrap();
    graph
        .connect_execution("public", "completed", "return")
        .unwrap();
    let (mut p, mut key) = program(graph, "entry", vec![]);
    let signature = PublicInterfaceSignature {
        required_library_types: Default::default(),
        declaration_source: None,
        required_types: vec![],
        required_import_types: vec![],
        qualified: QualifiedInterface {
            project: p.owner.project,
            owner_asset: ids.next_raw(),
            definition: ids.generate(),
            export: ids.generate(),
        },
        kind: InterfaceKind::Function,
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
    if function {
        let entry = p.entries.remove(&key).unwrap();
        key = EntryKey::Function(ids.generate());
        p.entries.insert(key, entry);
    }
    mark_sources(&mut p);
    (p, key)
}

fn wrap_in_function(mut p: CompiledProgram, key: EntryKey) -> (CompiledProgram, EntryKey) {
    let mut ids = cell_id::SystemIdGenerator;
    let export = ids.generate();
    let child = p.entries.remove(&key).unwrap();
    p.entries.insert(EntryKey::Function(export), child);
    let mut graph = Graph::new();
    graph.add_node(Node::new("root", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "call",
        NodeKind::CallFunction {
            export,
            purity: Default::default(),
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        },
    ));
    graph.add_node(Node::new(
        "done",
        NodeKind::Return {
            outputs: BTreeMap::new(),
        },
    ));
    graph.connect_execution("root", "then", "call").unwrap();
    graph.connect_execution("call", "then", "done").unwrap();
    let graph_id = ids.generate();
    p.graphs.insert(graph_id, Arc::new(graph));
    let key = EntryKey::Handler(ids.generate());
    p.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: "root".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    mark_sources(&mut p);
    (p, key)
}

fn invocation(p: CompiledProgram, key: EntryKey, public: bool) -> ProgramInvocation {
    let constructor = if public {
        ProgramInvocation::new_public_synchronous
    } else {
        ProgramInvocation::new
    };
    constructor(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap()
}

fn suspended_ticket(vm: &ProgramInvocation) -> HostTaskHandle {
    match vm.state() {
        InvocationState::Suspended(Suspension::HostTask { ticket }) => *ticket,
        state => panic!("expected public receipt, got {state:?}"),
    }
}

#[test]
fn lifecycle_still_rejects_debug_and_public_call_before_host_dispatch() {
    let (p, key) = public_fixture(false);
    let mut vm = ProgramInvocation::new_synchronous(
        Arc::new(p),
        key,
        scope(),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(vm.set_debug_policy(DebugPolicy::default()).is_err());
    assert!(vm.debug_request_pause().is_err());
    let mut host = PublicHost::new(true);
    assert!(
        matches!(complete(&mut vm, &mut host, 1), InvocationState::Faulted(message)
        if message.contains("synchronous lifecycle"))
    );
    assert_eq!(
        (
            host.synchronous_calls,
            host.ordinary_calls,
            host.inner.tasks
        ),
        (0, 0, 0)
    );
}

#[test]
fn public_sync_and_nested_functions_use_only_the_synchronous_public_host_route() {
    for public in [false, true] {
        for function in [false, true] {
            for nested in [false, true] {
                let (p, key) = public_fixture(function);
                let (p, key) = if nested {
                    wrap_in_function(p, key)
                } else {
                    (p, key)
                };
                let mut vm = invocation(p, key, public);
                let mut host = PublicHost::new(true);
                assert!(matches!(
                    complete(&mut vm, &mut host, 1),
                    InvocationState::Suspended(_)
                ));
                let ticket = suspended_ticket(&vm);
                vm.resume(ResumePayload::HostTask {
                    ticket,
                    result: Ok(HostValues::new()),
                })
                .unwrap();
                assert!(matches!(
                    complete(&mut vm, &mut host, 1),
                    InvocationState::Completed(_)
                ));
                assert_eq!(
                    (
                        host.synchronous_calls,
                        host.ordinary_calls,
                        host.inner.tasks
                    ),
                    (1, 0, 1)
                );
            }
        }
    }
}

#[test]
fn ordinary_handler_keeps_async_route_and_sync_frames_reject_async_before_begin() {
    for (public, function) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut p, key) = public_fixture(function);
        for import in p.imports.values_mut() {
            import.signature.kind = InterfaceKind::Command;
        }
        let mut vm = invocation(p, key, public);
        let mut host = PublicHost::new(false);
        let state = complete(&mut vm, &mut host, 1);
        if !public && !function {
            assert!(matches!(state, InvocationState::Suspended(_)));
            assert_eq!((host.synchronous_calls, host.ordinary_calls), (0, 1));
        } else {
            assert!(
                matches!(state, InvocationState::Faulted(message) if message.contains("suspending public interface"))
            );
            assert_eq!(
                (
                    host.synchronous_calls,
                    host.ordinary_calls,
                    host.inner.tasks
                ),
                (0, 0, 0)
            );
        }
    }
}

#[test]
fn legacy_host_default_does_not_start_async_work_for_a_function() {
    let (p, key) = public_fixture(true);
    let mut vm = invocation(p, key, false);
    let mut host = FakeHost::default();
    assert!(
        matches!(complete(&mut vm, &mut host, 1), InvocationState::Faulted(message)
        if message.contains("suspending public interface"))
    );
    assert_eq!(host.tasks, 0);
}

#[test]
fn synchronous_public_wait_preserves_each_accepted_debug_request_and_origin() {
    for public in [false, true] {
        for command in [
            DebugCommand::StepInto,
            DebugCommand::StepOver,
            DebugCommand::StepOut,
        ] {
            let (mut p, key) = public_fixture(false);
            // The synthetic target binding is not an author step destination.
            let graph = p.entries[&key].graph;
            p.sources
                .debug_sources
                .insert((graph, "self".into()), DebugSourceKind::ParameterBinding);
            let source = p
                .debug_sites()
                .into_iter()
                .find(|site| site.runtime_node == "public")
                .unwrap()
                .source;
            let mut vm = invocation(p, key, public);
            vm.set_debug_policy(DebugPolicy {
                breakpoints: vec![source],
                granularity: DebugGranularity::Node,
                ..Default::default()
            })
            .unwrap();
            let mut host = PublicHost::new(true);
            let pause = match complete(&mut vm, &mut host, 1) {
                InvocationState::DebugPaused(pause) => *pause,
                state => panic!("expected breakpoint, got {state:?}"),
            };
            assert_eq!(pause.cursor.runtime_node, "public");
            assert_eq!(pause.cursor.phase, DebugPhase::BeforeNode);
            vm.debug_resume(pause.generation, command).unwrap();
            let origin = vm.debug.as_ref().unwrap().origin;
            let cursor = vm.debug.as_ref().unwrap().origin_cursor.clone();
            let granularity = vm.debug.as_ref().unwrap().request_granularity;
            assert!(matches!(
                complete(&mut vm, &mut host, 1),
                InvocationState::Suspended(_)
            ));
            assert!(vm.debug_pause().is_none());
            assert_eq!(vm.debug_pending_command(), Some(command));
            assert_eq!(vm.debug.as_ref().unwrap().origin, origin);
            assert_eq!(vm.debug.as_ref().unwrap().origin_cursor, cursor);
            assert_eq!(vm.debug.as_ref().unwrap().request_granularity, granularity);
            let ticket = suspended_ticket(&vm);
            vm.resume(ResumePayload::HostTask {
                ticket,
                result: Ok(HostValues::new()),
            })
            .unwrap();
            assert_eq!(vm.debug_pending_command(), Some(command));
            vm.debug_clear_step_request();
            assert!(matches!(
                complete(&mut vm, &mut host, 1),
                InvocationState::Completed(_)
            ));
            assert_eq!(host.synchronous_calls, 1);
        }
    }
}

#[test]
fn clear_step_request_preserves_real_pause_or_suspension_and_never_replays_public_call() {
    let (p, key) = public_fixture(false);
    let mut vm = invocation(p, key, true);
    vm.set_debug_policy(DebugPolicy {
        stop_on_entry: true,
        ..Default::default()
    })
    .unwrap();
    let mut host = PublicHost::new(true);
    let pause = match complete(&mut vm, &mut host, 1) {
        InvocationState::DebugPaused(pause) => *pause,
        state => panic!("expected entry pause, got {state:?}"),
    };
    vm.debug_clear_step_request();
    assert_eq!(vm.debug_pause(), Some(&pause));
    vm.debug_resume(pause.generation, DebugCommand::Continue)
        .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Suspended(_)
    ));
    let ticket = suspended_ticket(&vm);
    let steps = vm.steps_used();
    vm.debug_clear_step_request();
    assert_eq!(vm.debug_pending_command(), None);
    assert!(vm.debug.as_ref().unwrap().origin.is_none());
    assert!(vm.debug.as_ref().unwrap().origin_cursor.is_none());
    assert!(vm.debug.as_ref().unwrap().request_granularity.is_none());
    assert_eq!(suspended_ticket(&vm), ticket);
    assert_eq!(vm.steps_used(), steps);
    assert_eq!(vm.step(&mut host, 32).steps_consumed, 0);
    vm.resume(ResumePayload::HostTask {
        ticket,
        result: Ok(HostValues::new()),
    })
    .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert!(
        vm.resume(ResumePayload::HostTask {
            ticket,
            result: Ok(HostValues::new())
        })
        .is_err()
    );
    assert_eq!(host.synchronous_calls, 1);
}

#[test]
fn public_sync_rejects_async_nodes_in_root_and_child_frames_before_upstream_host_queries() {
    let mut ids = cell_id::SystemIdGenerator;
    let event = ids.generate();
    let import = ids.generate();
    let export = ids.generate();
    for kind in [
        NodeKind::Yield,
        NodeKind::Delay,
        NodeKind::WaitEvent {
            event,
            outputs: BTreeMap::new(),
        },
        NodeKind::HostTask {
            operation: HostOperation::UiCreate,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        },
        NodeKind::CallTask {
            export,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        },
        NodeKind::SubscribePublicSignal { import, event },
    ] {
        for nested in [false, true] {
            let mut graph = Graph::new();
            graph.add_node(Node::new("entry", NodeKind::BeginPlay));
            graph.add_node(Node::new("forbidden", kind.clone()));
            graph
                .connect_execution("entry", "then", "forbidden")
                .unwrap();
            let query = double_spec(HostOperation::UiGetValue);
            graph.add_node(Node::new(
                "upstream",
                NodeKind::HostQuery {
                    operation: query.operation,
                    inputs: BTreeMap::new(),
                    outputs: [
                        ("left".into(), ValueType::Int),
                        ("right".into(), ValueType::Int),
                    ]
                    .into(),
                },
            ));
            if matches!(kind, NodeKind::Delay) {
                graph
                    .connect("upstream", "left", "forbidden", "duration")
                    .unwrap();
            }
            let (mut p, key) = program(graph, "entry", vec![]);
            p.required_specs.push(query.clone());
            if matches!(kind, NodeKind::SubscribePublicSignal { .. }) {
                let (sample, _) = public_fixture(false);
                let mut declaration = sample.imports.into_values().next().unwrap();
                declaration.resource.project = p.owner.project;
                declaration.signature.qualified.project = p.owner.project;
                declaration.signature.kind = InterfaceKind::Event;
                p.imports.insert(import, declaration);
                p.event_schemas.insert(event, vec![]);
            }
            let (p, key) = if nested {
                wrap_in_function(p, key)
            } else {
                (p, key)
            };
            let mut vm = invocation(p, key, true);
            let mut host = FakeHost {
                specs: vec![query],
                ..Default::default()
            };
            assert!(
                matches!(complete(&mut vm, &mut host, 1), InvocationState::Faulted(message)
                if message.contains("public synchronous"))
            );
            assert_eq!((host.queries, host.commands, host.tasks), (0, 0, 0));
        }
    }
}

#[test]
fn public_sync_breakpoint_step_and_cpu_slices_reuse_committed_effect_outputs() {
    let spec = double_spec(HostOperation::RuntimeLog);
    let variable = cell_id::SystemIdGenerator.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("entry", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "effect",
        NodeKind::HostCommand {
            operation: spec.operation,
            inputs: BTreeMap::new(),
            outputs: [
                ("left".into(), ValueType::Int),
                ("right".into(), ValueType::Int),
            ]
            .into(),
        },
    ));
    graph.add_node(Node::new("add", NodeKind::Add));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    graph.connect("effect", "left", "add", "lhs").unwrap();
    graph.connect("effect", "right", "add", "rhs").unwrap();
    graph.connect("add", "sum", "set", "value").unwrap();
    graph.connect_execution("entry", "then", "effect").unwrap();
    graph.connect_execution("effect", "then", "set").unwrap();
    let (mut p, key) = program(graph, "entry", vec![]);
    p.required_specs.push(spec.clone());
    mark_sources(&mut p);
    let source = p
        .debug_sites()
        .into_iter()
        .find(|site| site.runtime_node == "effect")
        .unwrap()
        .source;
    let mut vm = invocation(p, key, true);
    vm.set_debug_policy(DebugPolicy {
        breakpoints: vec![source],
        granularity: DebugGranularity::Node,
        ..Default::default()
    })
    .unwrap();
    let mut host = FakeHost {
        specs: vec![spec],
        ..Default::default()
    };
    let before = match complete(&mut vm, &mut host, 1) {
        InvocationState::DebugPaused(pause) => *pause,
        state => panic!("expected effect breakpoint, got {state:?}"),
    };
    assert_eq!(host.commands, 0);
    vm.debug_resume(before.generation, DebugCommand::StepOver)
        .unwrap();
    let after = match complete(&mut vm, &mut host, 1) {
        InvocationState::DebugPaused(pause) => *pause,
        state => panic!("expected next node step, got {state:?}"),
    };
    assert_eq!(after.cursor.runtime_node, "set");
    assert_eq!(host.commands, 1);
    let steps = vm.steps_used();
    vm.debug_snapshot(after.generation, Default::default())
        .unwrap();
    assert_eq!(vm.steps_used(), steps);
    assert_eq!(host.commands, 1);
    vm.debug_resume(after.generation, DebugCommand::Continue)
        .unwrap();
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.commands, 1);
    assert_eq!(host.variables[&variable], Value::Int(3));
}
