//! P5 regressions use the real Scheduler, public ABI and paused ProgramInvocation.
use super::*;

#[derive(Default)]
pub(super) struct PublicFunctionHost {
    pub(super) calls: Vec<(InvocationScope, EffectCallId, i64)>,
    pub(super) cancel_calls: Vec<(InvocationScope, HostTaskHandle)>,
}

impl HostDispatcher for PublicFunctionHost {
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.cancel_calls.push((*scope, ticket));
    }

    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        builtin_operation_specs()
            .into_iter()
            .find(|spec| spec.operation == operation && operation == HostOperation::RuntimeLog)
    }

    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String> {
        assert_eq!(operation, HostOperation::RuntimeLog);
        let Value::Int(value) = arguments["value"] else {
            return Err("P5 log expects an integer".into());
        };
        self.calls.push((*scope, call.clone(), value));
        Ok(Default::default())
    }
}

impl PublicFunctionHost {
    fn values(&self, instance: InstanceHandle) -> Vec<i64> {
        self.calls
            .iter()
            .filter(|(scope, _, _)| scope.instance == instance)
            .map(|(_, _, value)| *value)
            .collect()
    }
}

#[derive(Default)]
struct FixtureOptions {
    nested: bool,
    delay: bool,
    tiny_slices: bool,
}

pub(super) struct PublicFunctionFixture {
    pub(super) session: RunSession,
    pub(super) host: PublicFunctionHost,
    pub(super) callers: [InstanceHandle; 2],
    pub(super) target: InstanceHandle,
    pub(super) other_target: InstanceHandle,
    pub(super) leaf: Option<InstanceHandle>,
    pub(super) caller_result: VariableId,
    pub(super) caller_effects: VariableId,
    pub(super) target_result: VariableId,
    pub(super) target_effects: VariableId,
    pub(super) queued_effects: VariableId,
    pub(super) entry: EntryKey,
    pub(super) queued_entry: EntryKey,
    pub(super) queued_event: EventId,
    pub(super) queued_port: PortId,
    pub(super) target_port: PortId,
    pub(super) caller_source: DefinitionSourceKey,
    pub(super) target_source: DefinitionSourceKey,
    pub(super) leaf_source: Option<DefinitionSourceKey>,
    pub(super) caller_sites: BTreeMap<String, SourceLocation>,
    pub(super) target_sites: BTreeMap<String, SourceLocation>,
    pub(super) leaf_sites: BTreeMap<String, SourceLocation>,
    pub(super) cached_pin: SourceLocation,
    pub(super) function_entry: EntryKey,
}

fn frozen_source(ids: &mut SequenceIdGenerator, source: SourceOwner) -> DefinitionSourceKey {
    DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: source.project,
            resource: source.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published {
                revision: ids.generate::<OwnerId>().into_raw(),
            },
        },
        definition: source.definition,
    }
}

// IDs belong to the actual graph nodes and data pins, never to a dummy breakpoint graph.
fn map_graph(
    ids: &mut SequenceIdGenerator,
    program: &mut CompiledProgram,
    graph: GraphId,
) -> BTreeMap<String, SourceLocation> {
    let mut sites = BTreeMap::new();
    for (name, node) in &program.graphs[&graph].nodes {
        let source = SourceLocation {
            owner: program.owner,
            graph,
            node: Some(ids.generate()),
            pin: None,
            port: None,
        };
        program
            .sources
            .nodes
            .insert((graph, name.clone()), source.clone());
        sites.insert(name.clone(), source.clone());
        for pin in node.input_types.keys().chain(node.output_types.keys()) {
            program.sources.pins.insert(
                (graph, name.clone(), pin.clone()),
                SourceLocation {
                    pin: Some(ids.generate()),
                    ..source.clone()
                },
            );
        }
    }
    sites
}

fn constant(graph: &mut Graph, name: &str, value: Value) {
    graph.add_node(Node::new(name, NodeKind::Const { value }));
}

fn log_node(graph: &mut Graph, name: &str) {
    graph.add_node(Node::new(
        name,
        NodeKind::HostCommand {
            operation: HostOperation::RuntimeLog,
            inputs: BTreeMap::from([("value".into(), ValueType::Any)]),
            outputs: Default::default(),
        },
    ));
}

fn increment(graph: &mut Graph, prefix: &str, variable: VariableId) -> String {
    let get = format!("{prefix}_get");
    let one = format!("{prefix}_one");
    let add = format!("{prefix}_add");
    graph.add_node(Node::new(
        &get,
        NodeKind::GetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    constant(graph, &one, Value::Int(1));
    graph.add_node(Node::new(&add, NodeKind::Add));
    graph.add_node(Node::new(
        prefix,
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    graph.connect(&get, "out", &add, "lhs").unwrap();
    graph.connect(&one, "out", &add, "rhs").unwrap();
    graph.connect(&add, "sum", prefix, "value").unwrap();
    prefix.into()
}

fn signature(
    source: SourceOwner,
    export: ExportId,
    input: PortId,
    output: PortId,
) -> PublicInterfaceSignature {
    PublicInterfaceSignature {
        declaration_source: None,
        required_types: vec![],
        required_import_types: vec![],
        qualified: QualifiedInterface {
            project: source.project,
            owner_asset: source.resource,
            definition: source.definition,
            export,
        },
        kind: InterfaceKind::Function,
        inputs: vec![PortDeclaration {
            id: input,
            name: "value".into(),
            data_type: PinType::Integer,
        }],
        outputs: vec![PortDeclaration {
            id: output,
            name: "result".into(),
            data_type: PinType::Integer,
        }],
    }
}

fn public_call(graph: &mut Graph, import: ImportId, input: PortId, output: PortId) {
    graph.add_node(Node::new(
        "call",
        NodeKind::PublicCall {
            import,
            inputs: BTreeMap::from([
                ("target".into(), ValueType::Handle),
                (input.to_string(), ValueType::Int),
            ]),
            outputs: BTreeMap::from([(output.to_string(), ValueType::Int)]),
        },
    ));
    graph.connect("target", "out", "call", "target").unwrap();
    graph
        .connect("input", "out", "call", &input.to_string())
        .unwrap();
}

struct Downstream {
    resource: FrozenResourceRef,
    signature: PublicInterfaceSignature,
    target: InstanceHandle,
}

fn function_program(
    ids: &mut SequenceIdGenerator,
    source: DefinitionSourceKey,
    signature: PublicInterfaceSignature,
    effects: VariableId,
    result: VariableId,
    delay: bool,
    downstream: Option<Downstream>,
) -> (
    Arc<CompiledProgram>,
    BTreeMap<String, SourceLocation>,
    SourceLocation,
) {
    let owner = SourceOwner {
        project: source.resource.project,
        resource: source.resource.resource,
        definition: source.definition,
    };
    let mut program = CompiledProgram::new(owner);
    program.definition_source = Some(source);
    program.required_specs.push(
        PublicFunctionHost::default()
            .operation_spec(HostOperation::RuntimeLog)
            .unwrap(),
    );
    program
        .variables
        .insert(effects, (ValueType::Int, Value::Int(0)));
    program
        .variables
        .insert(result, (ValueType::Int, Value::Int(0)));
    let input = signature.inputs[0].id;
    let output = signature.outputs[0].id;
    let export = signature.qualified.export;
    let key = EntryKey::Function(export);
    let graph_id = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: input.to_string(),
            ty: ValueType::Int,
        },
    ));
    let bump = increment(&mut graph, "bump", effects);
    graph.add_node(Node::new(
        "cache",
        NodeKind::SetVariable {
            variable: result,
            ty: ValueType::Int,
        },
    ));
    if delay {
        constant(&mut graph, "duration", Value::Float(0.5));
        graph.add_node(Node::new("delay", NodeKind::Delay));
        graph
            .connect("duration", "out", "delay", "duration")
            .unwrap();
        graph.connect_execution("begin", "then", "delay").unwrap();
        graph
            .connect_execution("delay", "completed", &bump)
            .unwrap();
    } else {
        graph.connect_execution("begin", "then", &bump).unwrap();
    }
    let (value_node, value_pin) = if let Some(downstream) = downstream {
        let import = ids.generate();
        program.imports.insert(
            import,
            CompiledInterfaceImport {
                resource: downstream.resource,
                signature: downstream.signature,
            },
        );
        constant(
            &mut graph,
            "target",
            Value::Handle(RuntimeHandle::Instance(downstream.target)),
        );
        public_call(&mut graph, import, input, output);
        graph.connect_execution(&bump, "then", "call").unwrap();
        graph
            .connect_execution("call", "completed", "cache")
            .unwrap();
        ("call", output.to_string())
    } else {
        constant(&mut graph, "one", Value::Int(1));
        graph.add_node(Node::new("sum", NodeKind::Add));
        graph.connect("input", "out", "sum", "lhs").unwrap();
        graph.connect("one", "out", "sum", "rhs").unwrap();
        graph.connect_execution(&bump, "then", "cache").unwrap();
        ("sum", "sum".into())
    };
    log_node(&mut graph, "effect");
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(output.to_string(), ValueType::Int)]),
        },
    ));
    graph
        .connect(value_node, &value_pin, "cache", "value")
        .unwrap();
    graph
        .connect(value_node, &value_pin, "effect", "value")
        .unwrap();
    graph
        .connect(value_node, &value_pin, "return", &output.to_string())
        .unwrap();
    graph.connect_execution("cache", "then", "effect").unwrap();
    graph.connect_execution("effect", "then", "return").unwrap();
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: input,
                name: "value".into(),
                ty: ValueType::Int,
            }],
            outputs: vec![EntryPort {
                id: output,
                name: "result".into(),
                ty: ValueType::Int,
            }],
        },
    );
    program.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature,
            implementation: CompiledPublicImplementation::Entry { entry: key },
        },
    );
    let sites = map_graph(ids, &mut program, graph_id);
    let cached_pin = program.sources.pins[&(graph_id, "cache".into(), "out".into())].clone();
    (Arc::new(program), sites, cached_pin)
}

fn mount_frozen(
    session: &mut RunSession,
    host: &mut PublicFunctionHost,
    program: Arc<CompiledProgram>,
) -> InstanceHandle {
    let source = program.definition_source.unwrap().resource;
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let handle = session
        .register_instance(owner, program, Default::default(), host)
        .unwrap();
    session.attach_source_resource(handle, source).unwrap();
    session.mount_owner(owner, host).unwrap();
    handle
}

pub(super) fn public_function_fixture(ids: &mut SequenceIdGenerator) -> PublicFunctionFixture {
    function_fixture_with_options(ids, FixtureOptions::default())
}

fn function_fixture_with_options(
    ids: &mut SequenceIdGenerator,
    options: FixtureOptions,
) -> PublicFunctionFixture {
    let caller_owner = owner(ids);
    let target_owner = owner(ids);
    let leaf_owner = owner(ids);
    let caller_source = frozen_source(ids, caller_owner);
    let target_source = frozen_source(ids, target_owner);
    let leaf_source = frozen_source(ids, leaf_owner);
    let export = ids.generate();
    let leaf_export = ids.generate();
    let import = ids.generate();
    let input = ids.generate();
    let output = ids.generate();
    let target_port: PortId = ids.generate();
    let queued_port: PortId = ids.generate();
    let caller_result = ids.generate();
    let caller_effects = ids.generate();
    let target_result = ids.generate();
    let target_effects = ids.generate();
    let queued_effects = ids.generate();
    let queued_event = ids.generate();
    let target_signature = signature(target_owner, export, input, output);
    let leaf_signature = signature(leaf_owner, leaf_export, input, output);
    let mut limits = RunLimits::default();
    if options.tiny_slices {
        limits.frame_steps = 1;
        limits.owner_slice_steps = 1;
    }
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    session
        .set_debug_capture_policy(DebugCapturePolicy::editor(), Default::default())
        .unwrap();
    session
        .freeze_resources(vec![
            caller_source.resource,
            target_source.resource,
            leaf_source.resource,
        ])
        .unwrap();
    let mut host = PublicFunctionHost::default();
    let mut leaf_sites = BTreeMap::new();
    let leaf = if options.nested {
        let (program, sites, _) = function_program(
            ids,
            leaf_source,
            leaf_signature.clone(),
            target_effects,
            target_result,
            false,
            None,
        );
        leaf_sites = sites;
        Some(mount_frozen(&mut session, &mut host, program))
    } else {
        None
    };
    let downstream = leaf.map(|target| Downstream {
        resource: leaf_source.resource,
        signature: leaf_signature,
        target,
    });
    let (program, target_sites, cached_pin) = function_program(
        ids,
        target_source,
        target_signature.clone(),
        target_effects,
        target_result,
        options.delay,
        downstream,
    );
    let target = mount_frozen(&mut session, &mut host, program.clone());
    let other_target = mount_frozen(&mut session, &mut host, program);
    let mut caller = CompiledProgram::new(caller_owner);
    caller.definition_source = Some(caller_source);
    caller
        .required_specs
        .push(host.operation_spec(HostOperation::RuntimeLog).unwrap());
    for variable in [caller_result, caller_effects, queued_effects] {
        caller
            .variables
            .insert(variable, (ValueType::Int, Value::Int(0)));
    }
    caller.imports.insert(
        import,
        CompiledInterfaceImport {
            resource: target_source.resource,
            signature: target_signature,
        },
    );
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "target",
        NodeKind::Input {
            name: target_port.to_string(),
            ty: ValueType::Handle,
        },
    ));
    constant(&mut graph, "input", Value::Int(41));
    constant(&mut graph, "before_value", Value::Int(10));
    constant(&mut graph, "after_value", Value::Int(20));
    log_node(&mut graph, "before");
    log_node(&mut graph, "after");
    public_call(&mut graph, import, input, output);
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable: caller_result,
            ty: ValueType::Int,
        },
    ));
    let bump = increment(&mut graph, "bump", caller_effects);
    graph
        .connect("before_value", "out", "before", "value")
        .unwrap();
    graph
        .connect("after_value", "out", "after", "value")
        .unwrap();
    graph
        .connect("call", &output.to_string(), "set", "value")
        .unwrap();
    graph.connect_execution("begin", "then", "before").unwrap();
    graph.connect_execution("before", "then", "call").unwrap();
    graph
        .connect_execution("call", "completed", "after")
        .unwrap();
    graph.connect_execution("after", "then", "set").unwrap();
    graph.connect_execution("set", "then", &bump).unwrap();
    let entry = self::entry(ids, &mut caller, graph, "begin");
    caller.entries.get_mut(&entry).unwrap().inputs = vec![EntryPort {
        id: target_port,
        name: "target".into(),
        ty: ValueType::Handle,
    }];
    let caller_graph = caller.entries[&entry].graph;
    let caller_sites = map_graph(ids, &mut caller, caller_graph);
    let mut queue = Graph::new();
    queue.add_node(Node::new("begin", NodeKind::BeginPlay));
    queue.add_node(Node::new(
        "value",
        NodeKind::Input {
            name: queued_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    log_node(&mut queue, "effect");
    let bump = increment(&mut queue, "bump", queued_effects);
    queue.connect("value", "out", "effect", "value").unwrap();
    queue.connect_execution("begin", "then", "effect").unwrap();
    queue.connect_execution("effect", "then", &bump).unwrap();
    let queued_entry = self::entry(ids, &mut caller, queue, "begin");
    let queue_inputs = vec![EntryPort {
        id: queued_port,
        name: "value".into(),
        ty: ValueType::Int,
    }];
    caller.entries.get_mut(&queued_entry).unwrap().inputs = queue_inputs.clone();
    caller.event_schemas.insert(queued_event, queue_inputs);
    caller.handlers.push(CompiledHandler {
        event: queued_event,
        entry: queued_entry,
        order: 0,
        host_event: "p5.queue".into(),
        target: None,
    });
    let queue_graph = caller.entries[&queued_entry].graph;
    map_graph(ids, &mut caller, queue_graph);
    let caller = Arc::new(caller);
    let callers = [
        mount_frozen(&mut session, &mut host, caller.clone()),
        mount_frozen(&mut session, &mut host, caller),
    ];
    PublicFunctionFixture {
        session,
        host,
        callers,
        target,
        other_target,
        leaf,
        caller_result,
        caller_effects,
        target_result,
        target_effects,
        queued_effects,
        entry,
        queued_entry,
        queued_event,
        queued_port,
        target_port,
        caller_source,
        target_source,
        leaf_source: leaf.map(|_| leaf_source),
        caller_sites,
        target_sites,
        leaf_sites,
        cached_pin,
        function_entry: EntryKey::Function(export),
    }
}

impl PublicFunctionFixture {
    pub(super) fn start_caller(&mut self, index: usize) -> TaskId {
        let target = [self.target, self.other_target][index];
        self.session
            .start(
                self.callers[index],
                self.entry,
                BTreeMap::from([(
                    self.target_port,
                    Value::Handle(RuntimeHandle::Instance(target)),
                )]),
            )
            .unwrap()
    }

    fn breakpoints(&mut self, caller: &[&str], target: &[&str], leaf: &[&str]) {
        let mut policies = vec![];
        for (source, sites, names) in [
            (Some(self.caller_source), &self.caller_sites, caller),
            (Some(self.target_source), &self.target_sites, target),
            (self.leaf_source, &self.leaf_sites, leaf),
        ] {
            if let Some(source) = source.filter(|_| !names.is_empty()) {
                policies.push((
                    source,
                    DebugPolicy {
                        source: Some(source),
                        breakpoints: names.iter().map(|name| sites[*name].clone()).collect(),
                        granularity: DebugGranularity::Node,
                        stop_on_entry: false,
                    },
                ));
            }
        }
        self.session.set_debug_source_policies(policies).unwrap();
    }

    fn pause_at_call(&mut self) -> DebugTaskLease {
        self.breakpoints(&["call"], &[], &[]);
        self.start_caller(0);
        let lease = await_pause(&mut self.session, &mut self.host);
        assert_site(
            &self.session,
            &lease,
            self.callers[0],
            &self.caller_sites["call"],
        );
        lease
    }

    fn finish(&mut self) {
        if let Some(lease) = self.session.debug_selection() {
            self.session
                .debug_control(&lease, DebugCommand::Continue, &mut self.host)
                .unwrap();
        } else if self.session.observe().state == RunState::Paused {
            self.session.resume().unwrap();
        }
        finish_idle(&mut self.session, &mut self.host);
    }

    fn assert_once(&self, index: usize) {
        let caller = self.callers[index];
        let target = [self.target, self.other_target][index];
        assert_eq!(
            self.session.variable(caller, self.caller_result).unwrap(),
            Value::Int(42)
        );
        assert_eq!(
            self.session.variable(caller, self.caller_effects).unwrap(),
            Value::Int(1)
        );
        assert_eq!(
            self.session.variable(target, self.target_result).unwrap(),
            Value::Int(42)
        );
        assert_eq!(
            self.session.variable(target, self.target_effects).unwrap(),
            Value::Int(1)
        );
        assert_eq!(self.host.values(caller), vec![10, 20]);
        assert_eq!(self.host.values(target), vec![42]);
        assert!(
            self.session.observe().diagnostics.is_empty(),
            "{:?}",
            self.session.observe().diagnostics
        );
        assert!(self.session.observe_public_calls().is_empty());
        assert!(self.session.scheduler.host_tickets.is_empty());
    }
}

fn await_pause(session: &mut RunSession, host: &mut dyn HostDispatcher) -> DebugTaskLease {
    for _ in 0..512 {
        session.tick(Duration::ZERO, host).unwrap();
        if let Some(lease) = session.debug_selection() {
            assert!(lease.core_pause_generation.is_some());
            return lease;
        }
    }
    panic!(
        "P5 did not reach a real pause: {:?}",
        session.observe().diagnostics
    );
}

fn step(
    session: &mut RunSession,
    host: &mut dyn HostDispatcher,
    lease: &DebugTaskLease,
    command: DebugCommand,
) -> DebugAdvanceReport {
    let mut report = session
        .debug_control_with_granularity(lease, command, DebugGranularity::Node, host)
        .unwrap();
    for _ in 0..512 {
        assert!(report.install.is_none());
        if !matches!(report.state, DebugTargetState::Yielded) {
            return report;
        }
        report = session
            .debug_advance(
                report
                    .lease
                    .as_ref()
                    .expect("Yielded must carry the actual fresh lease"),
                host,
            )
            .unwrap();
    }
    panic!("P5 step exhausted its bounded slices");
}

fn finish_idle(session: &mut RunSession, host: &mut dyn HostDispatcher) {
    for _ in 0..1024 {
        session.tick(Duration::ZERO, host).unwrap();
        assert_ne!(
            session.observe().state,
            RunState::Paused,
            "unexpected breakpoint during completion"
        );
        if session.observe().tasks == 0 && session.observe().queued_events == 0 {
            return;
        }
    }
    panic!(
        "P5 completion retained work: {:?}",
        session.observe().diagnostics
    );
}

fn assert_site(
    session: &RunSession,
    lease: &DebugTaskLease,
    instance: InstanceHandle,
    source: &SourceLocation,
) {
    let snapshot = session.debug_frames(lease, Default::default()).unwrap();
    assert_eq!(
        lease.scope.instance, instance,
        "expected instance={instance:?}, source={source:?}; actual scope={:?}, cursor={:?}",
        lease.scope, snapshot.pause.cursor
    );
    assert_eq!(snapshot.scope, lease.scope);
    assert_eq!(
        &snapshot.pause.cursor.source, source,
        "expected instance={instance:?}; actual scope={:?}, cursor={:?}",
        lease.scope, snapshot.pause.cursor
    );
    assert_eq!(snapshot.pause.cursor.scope, lease.scope);
    assert_eq!(session.observe().state, RunState::Paused);
}

fn selected_frame(session: &RunSession, lease: &DebugTaskLease) -> DebugFrameLease {
    let snapshot = session.debug_frames(lease, Default::default()).unwrap();
    DebugFrameLease {
        task: lease.clone(),
        frame: snapshot.frames[0].frame,
    }
}

#[test]
fn cross_function_breakpoint_has_real_callee_cached_values_and_readonly_queries() {
    let mut fixture = public_function_fixture(&mut SequenceIdGenerator::new(105_000_000));
    fixture.breakpoints(&[], &["effect"], &[]);
    let caller_task = fixture.start_caller(0);
    let caller_scope = fixture.session.scheduler.tasks[&caller_task].scope;
    let lease = await_pause(&mut fixture.session, &mut fixture.host);
    assert_site(
        &fixture.session,
        &lease,
        fixture.target,
        &fixture.target_sites["effect"],
    );
    assert_ne!(lease.scope.invocation, caller_scope.invocation);
    let snapshot = fixture
        .session
        .debug_frames(&lease, Default::default())
        .unwrap();
    assert_eq!(snapshot.definition_source, Some(fixture.target_source));
    assert_eq!(snapshot.pause.reason, DebugPauseReason::Breakpoint);
    assert_eq!(snapshot.frames[0].entry, Some(fixture.function_entry));
    assert!(
        snapshot.frames[0]
            .arguments
            .iter()
            .any(|value| value.value == Some(Value::Int(41)))
    );
    let chain = fixture.session.debug_call_chain(&lease, 16).unwrap();
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].caller, caller_scope);
    assert_eq!(chain[0].target, lease.scope);
    assert_eq!(chain[0].kind, InterfaceKind::Function);
    let frame = selected_frame(&fixture.session, &lease);
    let before = (
        snapshot.steps_used,
        fixture.session.observe().active_time,
        fixture.host.calls.len(),
    );
    for _ in 0..3 {
        let watch = fixture
            .session
            .debug_watch(&frame, &fixture.cached_pin, Default::default())
            .unwrap();
        assert_eq!(watch.state, DebugPinState::Cached);
        assert_eq!(watch.value, Some(Value::Int(42)));
        assert_eq!(
            fixture
                .session
                .debug_frames(&lease, Default::default())
                .unwrap()
                .steps_used,
            before.0
        );
        assert_eq!(fixture.session.observe().active_time, before.1);
        assert_eq!(fixture.host.calls.len(), before.2);
        assert!(fixture.session.debug_call_chain(&lease, 0).is_err());
    }
    assert!(fixture.host.values(fixture.target).is_empty());
    fixture.finish();
    fixture.assert_once(0);
    assert!(
        fixture
            .session
            .debug_watch(&frame, &fixture.cached_pin, Default::default())
            .is_err()
    );
}

#[test]
fn step_into_and_out_transfer_actual_scopes_return_42_and_do_not_repeat_effects() {
    let mut fixture = public_function_fixture(&mut SequenceIdGenerator::new(105_010_000));
    let caller = fixture.pause_at_call();
    let call_ordinal = fixture
        .session
        .debug_frames(&caller, Default::default())
        .unwrap()
        .pause
        .cursor
        .ordinal;
    let old_frame = selected_frame(&fixture.session, &caller);
    let report = step(
        &mut fixture.session,
        &mut fixture.host,
        &caller,
        DebugCommand::StepInto,
    );
    assert!(matches!(report.state, DebugTargetState::Paused));
    let mut callee = report.lease.unwrap();
    let mut dependencies = std::collections::BTreeSet::new();
    for _ in 0..fixture.caller_sites.len() {
        if callee.scope.instance != fixture.callers[0] {
            break;
        }
        // A flow BeforeNode pause precedes input demand. Keep those actual
        // author nodes visible rather than pretending the call has begun.
        let snapshot = fixture
            .session
            .debug_frames(&callee, Default::default())
            .unwrap();
        let node = snapshot.pause.cursor.runtime_node.clone();
        assert!(
            matches!(node.as_str(), "input" | "target" | "call"),
            "unexpected caller pause before transfer: {:?}",
            snapshot.pause.cursor
        );
        assert!(
            dependencies.insert(node.clone()),
            "caller dependency was revisited: {:?}",
            snapshot.pause.cursor
        );
        assert_site(
            &fixture.session,
            &callee,
            fixture.callers[0],
            &fixture.caller_sites[&node],
        );
        if node == "call" {
            assert_eq!(snapshot.pause.cursor.phase, DebugPhase::BeforeEffect);
            assert_eq!(snapshot.pause.cursor.ordinal, call_ordinal);
        } else {
            assert_eq!(snapshot.pause.cursor.phase, DebugPhase::BeforeNode);
        }
        assert_eq!(snapshot.definition_source, Some(fixture.caller_source));
        assert_eq!(callee.scope, caller.scope);
        assert!(fixture.session.observe_public_calls().is_empty());
        assert_eq!(fixture.host.values(fixture.callers[0]), vec![10]);
        assert!(fixture.host.values(fixture.target).is_empty());
        assert_eq!(
            fixture
                .session
                .variable(fixture.target, fixture.target_effects)
                .unwrap(),
            Value::Int(0)
        );
        let report = step(
            &mut fixture.session,
            &mut fixture.host,
            &callee,
            DebugCommand::StepInto,
        );
        assert!(matches!(report.state, DebugTargetState::Paused));
        callee = report.lease.unwrap();
    }
    assert_site(
        &fixture.session,
        &callee,
        fixture.target,
        &fixture.target_sites["begin"],
    );
    assert_ne!(callee.scope.invocation, caller.scope.invocation);
    assert!(
        fixture
            .session
            .debug_frame(&old_frame, Default::default())
            .is_err()
    );
    let report = step(
        &mut fixture.session,
        &mut fixture.host,
        &callee,
        DebugCommand::StepOut,
    );
    assert!(matches!(report.state, DebugTargetState::Paused));
    let returned = report.lease.unwrap();
    assert_site(
        &fixture.session,
        &returned,
        fixture.callers[0],
        &fixture.caller_sites["after"],
    );
    assert_eq!(returned.scope, caller.scope);
    assert_ne!(returned.pause_generation, caller.pause_generation);
    assert!(fixture.session.debug_call_chain(&callee, 16).is_err());
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.caller_result)
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        fixture
            .session
            .scheduler
            .active
            .get(&fixture.callers[0].owner.owner),
        Some(&caller.scope.task)
    );
    fixture.finish();
    fixture.assert_once(0);
}

#[test]
fn step_over_runs_public_function_to_caller_boundary_once() {
    let mut fixture = function_fixture_with_options(
        &mut SequenceIdGenerator::new(105_020_000),
        FixtureOptions {
            tiny_slices: true,
            ..Default::default()
        },
    );
    let caller = fixture.pause_at_call();
    let report = step(
        &mut fixture.session,
        &mut fixture.host,
        &caller,
        DebugCommand::StepOver,
    );
    assert!(matches!(report.state, DebugTargetState::Paused));
    let returned = report.lease.unwrap();
    assert_site(
        &fixture.session,
        &returned,
        fixture.callers[0],
        &fixture.caller_sites["after"],
    );
    assert_eq!(returned.scope, caller.scope);
    assert_eq!(fixture.host.values(fixture.target), vec![42]);
    assert_eq!(fixture.host.values(fixture.callers[0]), vec![10]);
    assert!(
        fixture
            .session
            .debug_call_chain(&returned, 16)
            .unwrap()
            .is_empty()
    );
    fixture.finish();
    fixture.assert_once(0);
}

#[test]
fn step_over_honors_callee_source_breakpoint_before_host_effect() {
    let mut fixture = public_function_fixture(&mut SequenceIdGenerator::new(105_030_000));
    fixture.breakpoints(&["call"], &["effect"], &[]);
    fixture.start_caller(0);
    let caller = await_pause(&mut fixture.session, &mut fixture.host);
    let report = step(
        &mut fixture.session,
        &mut fixture.host,
        &caller,
        DebugCommand::StepOver,
    );
    assert!(matches!(report.state, DebugTargetState::Paused));
    let callee = report.lease.unwrap();
    assert_site(
        &fixture.session,
        &callee,
        fixture.target,
        &fixture.target_sites["effect"],
    );
    assert_eq!(
        fixture
            .session
            .debug_frames(&callee, Default::default())
            .unwrap()
            .pause
            .reason,
        DebugPauseReason::Breakpoint
    );
    assert!(fixture.host.values(fixture.target).is_empty());
    assert_eq!(
        fixture
            .session
            .variable(fixture.target, fixture.target_effects)
            .unwrap(),
        Value::Int(1)
    );
    fixture.finish();
    fixture.assert_once(0);
}

#[test]
fn stepping_keeps_unrelated_owner_timer_queued_caller_and_events_frozen_and_fifo() {
    let mut ids = SequenceIdGenerator::new(105_040_000);
    let mut fixture = function_fixture_with_options(
        &mut ids,
        FixtureOptions {
            tiny_slices: true,
            ..Default::default()
        },
    );
    let (delay, delay_variable, delay_entry) = delay_program(&mut ids);
    let timer = instance(
        &mut fixture.session,
        &mut fixture.host,
        OwnerKind::Ui,
        delay,
    );
    fixture
        .session
        .start(timer, delay_entry, Default::default())
        .unwrap();
    for _ in 0..256 {
        fixture
            .session
            .tick(Duration::ZERO, &mut fixture.host)
            .unwrap();
        if !fixture.session.scheduler.timers.is_empty() {
            break;
        }
    }
    assert_eq!(fixture.session.scheduler.timers.len(), 1);
    let (counter, counter_variable, _, counter_entry) = counter(&mut ids);
    let unrelated = instance(
        &mut fixture.session,
        &mut fixture.host,
        OwnerKind::Ui,
        counter,
    );
    fixture.breakpoints(&["call"], &[], &[]);
    fixture.start_caller(0);
    let queued = fixture
        .session
        .start(
            fixture.callers[0],
            fixture.queued_entry,
            BTreeMap::from([(fixture.queued_port, Value::Int(99))]),
        )
        .unwrap();
    for value in [100, 101] {
        fixture
            .session
            .emit(
                fixture.callers[0],
                fixture.queued_event,
                BTreeMap::from([(fixture.queued_port, Value::Int(value))]),
            )
            .unwrap();
    }
    let caller = await_pause(&mut fixture.session, &mut fixture.host);
    let unrelated_task = fixture
        .session
        .start(unrelated, counter_entry, Default::default())
        .unwrap();
    let unrelated_steps = fixture.session.scheduler.tasks[&unrelated_task]
        .vm
        .steps_used();
    let clock = fixture.session.observe().active_time;
    let events = fixture.session.observe().queued_events;
    let ready = fixture.session.observe().ready_items;
    assert_eq!(
        fixture
            .session
            .emit(
                fixture.callers[0],
                fixture.queued_event,
                BTreeMap::from([(fixture.queued_port, Value::Int(102))]),
            )
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Paused
    );
    assert!(
        fixture
            .session
            .debug_pause(
                TaskHandle {
                    instance: fixture.callers[0],
                    task: queued,
                    generation: 1
                },
                0
            )
            .is_err()
    );
    assert_eq!(fixture.session.debug_selection(), Some(caller.clone()));
    let report = step(
        &mut fixture.session,
        &mut fixture.host,
        &caller,
        DebugCommand::StepOver,
    );
    assert!(matches!(report.state, DebugTargetState::Paused));
    let returned = report.lease.unwrap();
    assert_site(
        &fixture.session,
        &returned,
        fixture.callers[0],
        &fixture.caller_sites["after"],
    );
    fixture
        .session
        .tick(Duration::from_secs(9), &mut fixture.host)
        .unwrap();
    assert_eq!(fixture.session.observe().active_time, clock);
    assert_eq!(fixture.session.observe().queued_events, events);
    assert_eq!(fixture.session.observe().ready_items, ready);
    assert_eq!(
        fixture.session.scheduler.tasks[&unrelated_task]
            .vm
            .steps_used(),
        unrelated_steps
    );
    assert_eq!(
        fixture.session.variable(timer, delay_variable).unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        fixture
            .session
            .variable(unrelated, counter_variable)
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.queued_effects)
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(fixture.host.values(fixture.callers[0]), vec![10]);
    fixture
        .session
        .debug_control(&returned, DebugCommand::Continue, &mut fixture.host)
        .unwrap();
    fixture
        .session
        .tick(Duration::from_secs(1), &mut fixture.host)
        .unwrap();
    finish_idle(&mut fixture.session, &mut fixture.host);
    assert_eq!(
        fixture.host.values(fixture.callers[0]),
        vec![10, 20, 99, 100, 101]
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.queued_effects)
            .unwrap(),
        Value::Int(3)
    );
    assert_eq!(
        fixture.session.variable(timer, delay_variable).unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        fixture
            .session
            .variable(unrelated, counter_variable)
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.caller_result)
            .unwrap(),
        Value::Int(42)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.target, fixture.target_effects)
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(fixture.host.values(fixture.target), vec![42]);
    assert!(fixture.session.observe().diagnostics.is_empty());
}

#[test]
fn cancel_or_close_retires_sync_chain_leases_and_reports_surviving_caller_failure() {
    for action in 0..3 {
        let mut fixture =
            public_function_fixture(&mut SequenceIdGenerator::new(105_050_000 + action));
        fixture.breakpoints(&[], &["effect"], &[]);
        fixture.start_caller(0);
        let lease = await_pause(&mut fixture.session, &mut fixture.host);
        let frame = selected_frame(&fixture.session, &lease);
        match action {
            0 => {
                let report = fixture
                    .session
                    .debug_control(&lease, DebugCommand::Cancel, &mut fixture.host)
                    .unwrap();
                assert!(matches!(report.state, DebugTargetState::Cancelled));
            }
            1 => {
                fixture
                    .session
                    .close_owner(fixture.target.owner, &mut fixture.host)
                    .unwrap();
            }
            _ => {
                fixture
                    .session
                    .close_owner(fixture.callers[0].owner, &mut fixture.host)
                    .unwrap();
            }
        }
        assert!(
            fixture
                .session
                .debug_frame(&frame, Default::default())
                .is_err()
        );
        assert!(fixture.session.debug_call_chain(&lease, 16).is_err());
        assert!(
            fixture
                .session
                .debug_control(&lease, DebugCommand::StepOver, &mut fixture.host)
                .is_err()
        );
        if fixture.session.observe().state == RunState::Paused {
            fixture.session.resume().unwrap();
        }
        finish_idle(&mut fixture.session, &mut fixture.host);
        assert!(fixture.session.observe_public_calls().is_empty());
        assert!(fixture.session.scheduler.host_tickets.is_empty());
        assert!(fixture.session.scheduler.timers.is_empty());
        assert!(fixture.host.values(fixture.target).is_empty());
        if action != 2 {
            assert_eq!(
                fixture
                    .session
                    .variable(fixture.callers[0], fixture.caller_result)
                    .unwrap(),
                Value::Int(0)
            );
            assert_eq!(
                fixture
                    .session
                    .variable(fixture.callers[0], fixture.caller_effects)
                    .unwrap(),
                Value::Int(0)
            );
            assert!(!fixture.session.observe().diagnostics.is_empty());
        } else {
            assert!(
                fixture
                    .session
                    .variable(fixture.callers[0], fixture.caller_result)
                    .is_err()
            );
            assert_eq!(
                fixture
                    .session
                    .variable(fixture.target, fixture.target_effects)
                    .unwrap(),
                Value::Int(1)
            );
        }
    }
}

#[test]
fn public_function_delay_rejects_before_target_host_effect_and_leaves_no_wait() {
    let mut fixture = function_fixture_with_options(
        &mut SequenceIdGenerator::new(105_060_000),
        FixtureOptions {
            delay: true,
            ..Default::default()
        },
    );
    fixture.start_caller(0);
    finish_idle(&mut fixture.session, &mut fixture.host);
    assert_eq!(fixture.host.values(fixture.callers[0]), vec![10]);
    assert!(fixture.host.values(fixture.target).is_empty());
    assert_eq!(
        fixture
            .session
            .variable(fixture.target, fixture.target_effects)
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.target, fixture.target_result)
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.caller_result)
            .unwrap(),
        Value::Int(0)
    );
    assert!(!fixture.session.observe().diagnostics.is_empty());
    assert!(fixture.session.scheduler.timers.is_empty());
    assert!(fixture.session.scheduler.host_tickets.is_empty());
    assert!(fixture.session.observe_public_calls().is_empty());
    assert_eq!(fixture.session.observe().waiting, 0);
}

#[test]
fn nested_sync_public_chain_steps_out_through_real_ancestors_and_returns_42_once() {
    let mut fixture = function_fixture_with_options(
        &mut SequenceIdGenerator::new(105_070_000),
        FixtureOptions {
            nested: true,
            tiny_slices: true,
            ..Default::default()
        },
    );
    fixture.breakpoints(&[], &[], &["effect"]);
    fixture.start_caller(0);
    let lease = await_pause(&mut fixture.session, &mut fixture.host);
    let leaf = fixture.leaf.unwrap();
    assert_site(
        &fixture.session,
        &lease,
        leaf,
        &fixture.leaf_sites["effect"],
    );
    assert_eq!(
        fixture
            .session
            .debug_frames(&lease, Default::default())
            .unwrap()
            .definition_source,
        fixture.leaf_source
    );
    let chain = fixture.session.debug_call_chain(&lease, 16).unwrap();
    assert_eq!(chain.len(), 2);
    assert!(
        chain
            .iter()
            .any(|link| link.caller.instance == fixture.callers[0]
                && link.target.instance == fixture.target)
    );
    assert!(
        chain
            .iter()
            .any(|link| link.caller.instance == fixture.target && link.target == lease.scope)
    );
    assert!(chain.iter().all(|link| link.kind == InterfaceKind::Function
        && link.caller.invocation != link.target.invocation));
    assert!(fixture.session.debug_call_chain(&lease, 1).is_err());
    let report = step(
        &mut fixture.session,
        &mut fixture.host,
        &lease,
        DebugCommand::StepOut,
    );
    assert!(matches!(report.state, DebugTargetState::Paused));
    let middle = report.lease.unwrap();
    assert_site(
        &fixture.session,
        &middle,
        fixture.target,
        &fixture.target_sites["cache"],
    );
    assert_eq!(
        fixture.session.debug_call_chain(&middle, 16).unwrap().len(),
        1
    );
    let report = step(
        &mut fixture.session,
        &mut fixture.host,
        &middle,
        DebugCommand::StepOut,
    );
    assert!(matches!(report.state, DebugTargetState::Paused));
    let caller = report.lease.unwrap();
    assert_site(
        &fixture.session,
        &caller,
        fixture.callers[0],
        &fixture.caller_sites["after"],
    );
    fixture.finish();
    fixture.assert_once(0);
    assert_eq!(fixture.host.values(leaf), vec![42]);
    assert_eq!(
        fixture
            .session
            .variable(leaf, fixture.target_effects)
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        fixture
            .session
            .variable(leaf, fixture.target_result)
            .unwrap(),
        Value::Int(42)
    );
}

#[test]
fn ordinary_public_calls_keep_caller_synchronous_sequence_ahead_of_queued_caller_events() {
    let mut fixture = function_fixture_with_options(
        &mut SequenceIdGenerator::new(105_080_000),
        FixtureOptions {
            tiny_slices: true,
            ..Default::default()
        },
    );
    fixture.start_caller(0);
    fixture
        .session
        .start(
            fixture.callers[0],
            fixture.queued_entry,
            BTreeMap::from([(fixture.queued_port, Value::Int(99))]),
        )
        .unwrap();
    fixture
        .session
        .emit(
            fixture.callers[0],
            fixture.queued_event,
            BTreeMap::from([(fixture.queued_port, Value::Int(100))]),
        )
        .unwrap();
    finish_idle(&mut fixture.session, &mut fixture.host);
    assert_eq!(
        fixture
            .host
            .calls
            .iter()
            .map(|(_, _, value)| *value)
            .collect::<Vec<_>>(),
        vec![10, 42, 20, 99, 100]
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.caller_result)
            .unwrap(),
        Value::Int(42)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.caller_effects)
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.queued_effects)
            .unwrap(),
        Value::Int(2)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.target, fixture.target_effects)
            .unwrap(),
        Value::Int(1)
    );
    assert!(fixture.session.observe().diagnostics.is_empty());
}

#[test]
fn shared_function_code_breakpoints_have_distinct_instance_invocation_and_frame_leases() {
    let mut fixture = public_function_fixture(&mut SequenceIdGenerator::new(105_090_000));
    assert!(Arc::ptr_eq(
        &fixture.session.instance(fixture.target).unwrap().program,
        &fixture
            .session
            .instance(fixture.other_target)
            .unwrap()
            .program
    ));
    fixture.breakpoints(&[], &["effect"], &[]);
    fixture.start_caller(0);
    let first = await_pause(&mut fixture.session, &mut fixture.host);
    assert_site(
        &fixture.session,
        &first,
        fixture.target,
        &fixture.target_sites["effect"],
    );
    let first_frame = selected_frame(&fixture.session, &first);
    assert_eq!(
        fixture
            .session
            .variable(fixture.other_target, fixture.target_result)
            .unwrap(),
        Value::Int(0)
    );
    fixture.start_caller(1);
    fixture
        .session
        .debug_control(&first, DebugCommand::Continue, &mut fixture.host)
        .unwrap();
    let second = await_pause(&mut fixture.session, &mut fixture.host);
    assert_site(
        &fixture.session,
        &second,
        fixture.other_target,
        &fixture.target_sites["effect"],
    );
    assert_ne!(first.scope, second.scope);
    assert_ne!(first.scope.invocation, second.scope.invocation);
    assert_eq!(
        fixture
            .session
            .debug_frames(&second, Default::default())
            .unwrap()
            .definition_source,
        Some(fixture.target_source)
    );
    assert!(
        fixture
            .session
            .debug_watch(&first_frame, &fixture.cached_pin, Default::default())
            .is_err()
    );
    let second_frame = selected_frame(&fixture.session, &second);
    assert_ne!(first_frame.frame, second_frame.frame);
    assert_eq!(
        fixture
            .session
            .debug_watch(&second_frame, &fixture.cached_pin, Default::default())
            .unwrap()
            .value,
        Some(Value::Int(42))
    );
    let chain = fixture.session.debug_call_chain(&second, 16).unwrap();
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].caller.instance, fixture.callers[1]);
    fixture.finish();
    fixture.assert_once(0);
    fixture.assert_once(1);
}

#[test]
fn exact_frozen_version_is_required_to_bind_callee_source_breakpoint() {
    let mut ids = SequenceIdGenerator::new(105_100_000);
    let mut fixture = public_function_fixture(&mut ids);
    let mut wrong = fixture.target_source;
    wrong.resource.version = ResourceVersion::Published {
        revision: ids.generate::<OwnerId>().into_raw(),
    };
    fixture
        .session
        .set_debug_source_policies(vec![(
            wrong,
            DebugPolicy {
                source: Some(wrong),
                breakpoints: vec![fixture.target_sites["effect"].clone()],
                granularity: DebugGranularity::Node,
                stop_on_entry: false,
            },
        )])
        .unwrap();
    fixture.start_caller(0);
    finish_idle(&mut fixture.session, &mut fixture.host);
    assert!(fixture.session.debug_selection().is_none());
    assert_eq!(
        fixture.session.debug_code_source(fixture.target).unwrap(),
        Some(fixture.target_source)
    );
    fixture.assert_once(0);
    fixture.breakpoints(&[], &["effect"], &[]);
    fixture.start_caller(1);
    let lease = await_pause(&mut fixture.session, &mut fixture.host);
    assert_site(
        &fixture.session,
        &lease,
        fixture.other_target,
        &fixture.target_sites["effect"],
    );
    fixture.finish();
    fixture.assert_once(1);
}

#[test]
fn asynchronous_public_task_origin_remains_a_distinct_real_invocation_and_wait() {
    let mut ids = SequenceIdGenerator::new(105_110_000);
    let (mut session, mut host, caller, target, caller_variable, target_variable, entry) =
        public_task_fixture(&mut ids);
    let caller_task = session.start(caller, entry, Default::default()).unwrap();
    let caller_scope = session.scheduler.tasks[&caller_task].scope;
    for _ in 0..64 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if !session.scheduler.timers.is_empty() {
            break;
        }
    }
    let links = session.observe_public_calls();
    assert_eq!(links.len(), 1);
    let link = &links[0];
    assert_eq!(link.kind, InterfaceKind::Task);
    assert_eq!(link.caller, caller_scope);
    assert_eq!(link.target.instance, target);
    assert_ne!(link.caller.invocation, link.target.invocation);
    assert_eq!(
        link.caller_effect.as_ref().unwrap().invocation,
        caller_scope.invocation
    );
    let lease = session
        .debug_pause(
            TaskHandle {
                instance: target,
                task: link.target.task,
                generation: 1,
            },
            17,
        )
        .unwrap();
    let targets = session.debug_targets(16).unwrap();
    assert!(targets.iter().any(|row| row.scope == link.caller));
    assert!(targets.iter().any(|row| row.scope == link.target));
    let chain = session.debug_call_chain(&lease, 16).unwrap();
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].caller, caller_scope);
    assert_eq!(chain[0].target, lease.scope);
    let clock = session.observe().active_time;
    let report = session
        .debug_control(&lease, DebugCommand::StepInto, &mut host)
        .unwrap();
    assert!(matches!(report.state, DebugTargetState::Waiting));
    assert_eq!(report.steps, 0);
    assert_eq!(session.observe().active_time, clock);
    assert_eq!(
        session.variable(target, target_variable).unwrap(),
        Value::Int(0)
    );
    let fresh = report.lease.unwrap();
    assert!(session.debug_call_chain(&lease, 16).is_err());
    session
        .debug_control(&fresh, DebugCommand::Continue, &mut host)
        .unwrap();
    session.tick(Duration::from_secs(1), &mut host).unwrap();
    finish_idle(&mut session, &mut host);
    assert_eq!(
        session.variable(caller, caller_variable).unwrap(),
        Value::Int(5)
    );
    assert_eq!(
        session.variable(target, target_variable).unwrap(),
        Value::Int(5)
    );
    assert!(session.observe_public_calls().is_empty());
    assert!(session.scheduler.host_tickets.is_empty());
}

#[test]
fn accepted_public_return_closed_before_caller_resume_never_cancels_a_platform_ticket() {
    let mut fixture = function_fixture_with_options(
        &mut SequenceIdGenerator::new(105_160_000),
        FixtureOptions {
            tiny_slices: true,
            ..Default::default()
        },
    );
    let caller_task = fixture.start_caller(0);
    let caller_scope = fixture.session.scheduler.tasks[&caller_task].scope;
    let mut accepted_ticket = None;
    for _ in 0..512 {
        fixture
            .session
            .tick(Duration::ZERO, &mut fixture.host)
            .unwrap();
        if fixture.session.public.requests.is_empty() {
            if let Some(task) = fixture.session.scheduler.tasks.get(&caller_task) {
                if let InvocationState::Suspended(Suspension::HostTask { ticket }) = task.vm.state()
                {
                    if fixture.session.public.sync_receipts.contains_key(ticket) {
                        accepted_ticket = Some(*ticket);
                        break;
                    }
                }
            }
        }
    }
    let ticket = accepted_ticket
        .expect("must reach accepted callee return before the caller consumes its reply");
    assert_eq!(ticket.instance, fixture.callers[0]);
    assert_eq!(
        fixture.session.public.sync_receipts.get(&ticket),
        Some(&caller_scope)
    );
    assert_eq!(
        fixture.session.scheduler.tasks[&caller_task].scope,
        caller_scope
    );
    assert_eq!(fixture.host.values(fixture.target), vec![42]);
    assert_eq!(fixture.host.values(fixture.callers[0]), vec![10]);
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.caller_result)
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.target, fixture.target_effects)
            .unwrap(),
        Value::Int(1)
    );
    assert!(fixture.host.cancel_calls.is_empty());
    fixture
        .session
        .close_owner(fixture.callers[0].owner, &mut fixture.host)
        .unwrap();
    assert!(
        fixture.host.cancel_calls.is_empty(),
        "accepted public receipt is owned by Runtime, not a platform task: {:?}",
        fixture.host.cancel_calls
    );
    assert!(fixture.session.public.sync_receipts.is_empty());
    assert!(fixture.session.public.requests.is_empty());
    assert!(fixture.session.scheduler.host_tickets.is_empty());
    assert!(!fixture.session.scheduler.tasks.contains_key(&caller_task));
    assert!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.caller_result)
            .is_err()
    );
    finish_idle(&mut fixture.session, &mut fixture.host);
    assert_eq!(fixture.host.values(fixture.callers[0]), vec![10]);
    assert_eq!(fixture.host.values(fixture.target), vec![42]);
    assert_eq!(
        fixture
            .session
            .variable(fixture.target, fixture.target_effects)
            .unwrap(),
        Value::Int(1)
    );
    assert!(fixture.host.cancel_calls.is_empty());
    assert!(fixture.session.public.sync_receipts.is_empty());
}

#[test]
fn global_continue_after_selecting_waiting_function_caller_resumes_the_saved_callee_pause_once() {
    let mut fixture = public_function_fixture(&mut SequenceIdGenerator::new(105_170_000));
    fixture.breakpoints(&[], &["effect"], &[]);
    let caller_task = fixture.start_caller(0);
    let callee = await_pause(&mut fixture.session, &mut fixture.host);
    assert_site(
        &fixture.session,
        &callee,
        fixture.target,
        &fixture.target_sites["effect"],
    );
    let chain = fixture.session.debug_call_chain(&callee, 16).unwrap();
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].caller.task, caller_task);
    let caller = fixture
        .session
        .debug_pause(
            TaskHandle {
                instance: fixture.callers[0],
                task: caller_task,
                generation: 1,
            },
            callee.host_generation,
        )
        .unwrap();
    assert_eq!(caller.scope, chain[0].caller);
    match fixture.session.debug_wait(&caller).unwrap().unwrap().kind {
        DebugWaitKind::HostTask { ticket } => assert_eq!(ticket, chain[0].ticket),
        kind => panic!("waiting caller must retain its exact public return ticket: {kind:?}"),
    }
    assert!(
        fixture.session.scheduler.tasks[&callee.scope.task]
            .vm
            .debug_pause()
            .is_some()
    );
    let clock = fixture.session.observe().active_time;
    let effects = fixture.host.calls.clone();
    assert_eq!(
        fixture
            .session
            .variable(fixture.target, fixture.target_effects)
            .unwrap(),
        Value::Int(1)
    );
    let report = fixture
        .session
        .debug_control(&caller, DebugCommand::Continue, &mut fixture.host)
        .unwrap();
    assert!(report.lease.is_none());
    assert_eq!(fixture.session.observe().state, RunState::Running);
    assert!(fixture.session.debug_selection().is_none());
    assert_eq!(fixture.session.observe().active_time, clock);
    assert_eq!(fixture.host.calls, effects);
    assert_eq!(
        fixture
            .session
            .variable(fixture.callers[0], fixture.caller_result)
            .unwrap(),
        Value::Int(0)
    );
    assert!(
        fixture.session.scheduler.tasks[&callee.scope.task]
            .vm
            .debug_pause()
            .is_none(),
        "global Continue must resume the saved callee Core pause even when the selected caller is waiting"
    );
    finish_idle(&mut fixture.session, &mut fixture.host);
    fixture.assert_once(0);
    assert!(fixture.host.cancel_calls.is_empty());
}

#[test]
fn global_continue_after_selecting_waiting_task_caller_preserves_delay_without_saved_pause() {
    let mut ids = SequenceIdGenerator::new(105_180_000);
    let (mut session, mut host, caller_instance, target, caller_variable, target_variable, entry) =
        public_task_fixture(&mut ids);
    let caller_task = session
        .start(caller_instance, entry, Default::default())
        .unwrap();
    for _ in 0..64 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if !session.scheduler.timers.is_empty() {
            break;
        }
    }
    let links = session.observe_public_calls();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].kind, InterfaceKind::Task);
    let callee = session
        .debug_pause(
            TaskHandle {
                instance: target,
                task: links[0].target.task,
                generation: 1,
            },
            74,
        )
        .unwrap();
    assert!(matches!(
        session.debug_wait(&callee).unwrap().unwrap().kind,
        DebugWaitKind::Delay { .. }
    ));
    assert!(
        session.scheduler.tasks[&callee.scope.task]
            .vm
            .debug_pause()
            .is_some()
    );
    let caller = session
        .debug_pause(
            TaskHandle {
                instance: caller_instance,
                task: caller_task,
                generation: 1,
            },
            74,
        )
        .unwrap();
    match session.debug_wait(&caller).unwrap().unwrap().kind {
        DebugWaitKind::HostTask { ticket } => assert_eq!(ticket, links[0].ticket),
        kind => panic!("async origin must retain the real return ticket: {kind:?}"),
    }
    let clock = session.observe().active_time;
    let timers = session.scheduler.timers.clone();
    let target_steps = session.scheduler.tasks[&callee.scope.task].vm.steps_used();
    session
        .debug_control(&caller, DebugCommand::Continue, &mut host)
        .unwrap();
    assert_eq!(session.observe().state, RunState::Running);
    assert_eq!(session.observe().active_time, clock);
    assert_eq!(session.scheduler.timers, timers);
    assert_eq!(
        session.scheduler.tasks[&callee.scope.task].vm.steps_used(),
        target_steps
    );
    assert_eq!(
        session.variable(caller_instance, caller_variable).unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        session.variable(target, target_variable).unwrap(),
        Value::Int(0)
    );
    assert!(
        session.scheduler.tasks[&callee.scope.task]
            .vm
            .debug_pause()
            .is_none(),
        "global Continue must retire the saved Core pause while preserving the actual Delay suspension"
    );
    assert!(matches!(
        session.scheduler.tasks[&callee.scope.task].vm.state(),
        InvocationState::Suspended(Suspension::Delay(_))
    ));
    session.tick(Duration::from_millis(600), &mut host).unwrap();
    finish_idle(&mut session, &mut host);
    assert_eq!(
        session.variable(caller_instance, caller_variable).unwrap(),
        Value::Int(5)
    );
    assert_eq!(
        session.variable(target, target_variable).unwrap(),
        Value::Int(5)
    );
    assert!(session.observe_public_calls().is_empty());
    assert!(session.scheduler.host_tickets.is_empty());
    assert!(session.scheduler.timers.is_empty());
    assert!(session.observe().diagnostics.is_empty());
}

#[test]
fn accepted_public_task_return_closed_before_caller_resume_never_cancels_a_platform_ticket() {
    let mut ids = SequenceIdGenerator::new(105_190_000);
    let (mut session, _, caller, target, caller_variable, target_variable, entry) =
        public_task_fixture(&mut ids);
    let mut host = PublicFunctionHost::default();
    session.limits.frame_steps = 1;
    session.limits.owner_slice_steps = 1;
    let caller_task = session.start(caller, entry, Default::default()).unwrap();
    for _ in 0..256 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if !session.scheduler.timers.is_empty() {
            break;
        }
    }
    assert_eq!(session.scheduler.timers.len(), 1);
    let origin = session.observe_public_calls();
    assert_eq!(origin.len(), 1);
    assert_eq!(origin[0].kind, InterfaceKind::Task);
    assert_eq!(origin[0].caller.task, caller_task);
    let ticket = origin[0].ticket;
    let mut accepted = false;
    for index in 0..512 {
        session
            .tick(
                if index == 0 {
                    Duration::from_millis(500)
                } else {
                    Duration::ZERO
                },
                &mut host,
            )
            .unwrap();
        let caller_suspended = session.scheduler.tasks.get(&caller_task).is_some_and(|task|
            matches!(task.vm.state(), InvocationState::Suspended(Suspension::HostTask { ticket: actual }) if *actual == ticket));
        let reply_queued = session
            .scheduler
            .ready
            .get(&caller.owner.owner)
            .is_some_and(|queue| {
                queue
                    .iter()
                    .any(|work| work.task == caller_task && work.resume.is_some())
            });
        if session.public.requests.is_empty() && caller_suspended && reply_queued {
            accepted = true;
            break;
        }
    }
    assert!(
        accepted,
        "must reach accepted public Task reply before the caller consumes it"
    );
    assert_eq!(
        session.variable(target, target_variable).unwrap(),
        Value::Int(5)
    );
    assert_eq!(
        session.variable(caller, caller_variable).unwrap(),
        Value::Int(0)
    );
    assert!(host.cancel_calls.is_empty());
    session.close_owner(caller.owner, &mut host).unwrap();
    assert!(
        host.cancel_calls.is_empty(),
        "accepted public Task reply must never be treated as a platform HostTask: {:?}",
        host.cancel_calls
    );
    assert!(session.public.requests.is_empty());
    assert!(session.public.sync_receipts.is_empty());
    assert!(session.scheduler.host_tickets.is_empty());
    assert!(!session.scheduler.tasks.contains_key(&caller_task));
    finish_idle(&mut session, &mut host);
    assert_eq!(
        session.variable(target, target_variable).unwrap(),
        Value::Int(5)
    );
    assert!(session.variable(caller, caller_variable).is_err());
    assert!(
        session
            .complete_host_task(ticket, Ok(Default::default()))
            .is_err()
    );
    assert!(host.cancel_calls.is_empty());
    assert!(host.calls.is_empty());
}

fn mapped_wait_program(
    ids: &mut SequenceIdGenerator,
    program: Arc<CompiledProgram>,
    entry: EntryKey,
) -> (Arc<CompiledProgram>, BTreeMap<String, SourceLocation>) {
    let mut program = program.as_ref().clone();
    program.definition_source = Some(frozen_source(ids, program.owner));
    let graph = program.entries[&entry].graph;
    let graphs = program.graphs.keys().copied().collect::<Vec<_>>();
    let mut selected = BTreeMap::new();
    for current in graphs {
        let sites = map_graph(ids, &mut program, current);
        if current == graph {
            selected = sites;
        }
    }
    (Arc::new(program), selected)
}

fn query_observation(session: &RunSession) -> (RunState, Duration, usize, usize, usize, usize) {
    let observation = session.observe();
    (
        observation.state,
        observation.active_time,
        observation.tasks,
        observation.waiting,
        observation.ready_items,
        observation.queued_events,
    )
}

#[test]
fn readonly_query_delay_reports_exact_active_time_remaining_without_advancing_timer() {
    let mut ids = SequenceIdGenerator::new(105_120_000);
    let (program, variable, entry) = delay_program(&mut ids);
    let (program, sites) = mapped_wait_program(&mut ids, program, entry);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let task = session.start(instance, entry, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().waiting, 1);
    let handle = TaskHandle {
        instance,
        task,
        generation: 1,
    };
    let lease = session.debug_pause(handle, 71).unwrap();
    let before = query_observation(&session);
    let steps = session.scheduler.tasks[&task].vm.steps_used();
    let timers = session.scheduler.timers.clone();
    for _ in 0..3 {
        let wait = session
            .debug_wait(&lease)
            .unwrap()
            .expect("real Delay must be observable");
        assert_eq!(wait.source.as_ref(), Some(&sites["delay"]));
        match wait.kind {
            DebugWaitKind::Delay { remaining } => assert_eq!(remaining, Duration::from_secs(1)),
            kind => panic!("expected real Delay, got {kind:?}"),
        }
        assert_eq!(query_observation(&session), before);
        assert_eq!(session.scheduler.tasks[&task].vm.steps_used(), steps);
        assert_eq!(session.scheduler.timers, timers);
        assert_eq!(session.debug_selection(), Some(lease.clone()));
        assert_eq!(session.variable(instance, variable).unwrap(), Value::Int(0));
    }
    session.tick(Duration::from_secs(9), &mut host).unwrap();
    assert_eq!(query_observation(&session), before);
    session
        .debug_control(&lease, DebugCommand::Continue, &mut host)
        .unwrap();
    session.tick(Duration::from_millis(250), &mut host).unwrap();
    let fresh = session.debug_pause(handle, 71).unwrap();
    assert!(session.debug_wait(&lease).is_err());
    match session.debug_wait(&fresh).unwrap().unwrap().kind {
        DebugWaitKind::Delay { remaining } => assert_eq!(remaining, Duration::from_millis(750)),
        kind => panic!("expected partially elapsed Delay, got {kind:?}"),
    }
    session
        .debug_control(&fresh, DebugCommand::Continue, &mut host)
        .unwrap();
    session.tick(Duration::from_millis(750), &mut host).unwrap();
    finish_idle(&mut session, &mut host);
    assert_eq!(session.variable(instance, variable).unwrap(), Value::Int(1));
    assert!(session.scheduler.timers.is_empty());
    assert!(session.debug_wait(&fresh).is_err());
}

#[test]
fn readonly_query_host_task_preserves_full_ticket_source_and_pending_completion() {
    let mut ids = SequenceIdGenerator::new(105_130_000);
    let (program, variable, entry) = host_task_program(&mut ids);
    let (program, sites) = mapped_wait_program(&mut ids, program, entry);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = FakeTasks::default();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let task = session.start(instance, entry, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.tickets.len(), 1);
    let ticket = host.tickets[0];
    assert_eq!(ticket.instance, instance);
    assert_eq!(session.scheduler.host_tickets.get(&ticket), Some(&task));
    let lease = session
        .debug_pause(
            TaskHandle {
                instance,
                task,
                generation: 1,
            },
            72,
        )
        .unwrap();
    let before = query_observation(&session);
    let steps = session.scheduler.tasks[&task].vm.steps_used();
    let tickets = session.scheduler.host_tickets.clone();
    for _ in 0..3 {
        let wait = session
            .debug_wait(&lease)
            .unwrap()
            .expect("real HostTask must be observable");
        assert_eq!(wait.source.as_ref(), Some(&sites["host"]));
        match wait.kind {
            DebugWaitKind::HostTask { ticket: observed } => assert_eq!(observed, ticket),
            kind => panic!("expected exact HostTask, got {kind:?}"),
        }
        assert_eq!(query_observation(&session), before);
        assert_eq!(session.scheduler.tasks[&task].vm.steps_used(), steps);
        assert_eq!(session.scheduler.host_tickets, tickets);
        assert_eq!(host.tickets, vec![ticket]);
        assert!(host.cancelled.is_empty());
        assert_eq!(
            session.variable(instance, variable).unwrap(),
            Value::Bool(false)
        );
    }
    let mut forged_ticket = ticket;
    forged_ticket.generation += 1;
    assert!(
        session
            .complete_host_task(
                forged_ticket,
                Ok(BTreeMap::from([("ok".into(), Value::Bool(true))]))
            )
            .is_err()
    );
    assert_eq!(query_observation(&session), before);
    session
        .complete_host_task(
            ticket,
            Ok(BTreeMap::from([("ok".into(), Value::Bool(true))])),
        )
        .unwrap();
    let held = query_observation(&session);
    for _ in 0..3 {
        match session.debug_wait(&lease).unwrap().unwrap().kind {
            DebugWaitKind::HostTask { ticket: observed } => assert_eq!(observed, ticket),
            kind => panic!("completion must remain unconsumed while paused: {kind:?}"),
        }
        assert_eq!(query_observation(&session), held);
        assert_eq!(session.scheduler.tasks[&task].vm.steps_used(), steps);
        assert_eq!(
            session.variable(instance, variable).unwrap(),
            Value::Bool(false)
        );
        assert_eq!(host.tickets.len(), 1);
    }
    assert!(
        session
            .complete_host_task(ticket, Ok(Default::default()))
            .is_err()
    );
    session.tick(Duration::from_secs(9), &mut host).unwrap();
    assert_eq!(query_observation(&session), held);
    session
        .debug_control(&lease, DebugCommand::Continue, &mut host)
        .unwrap();
    finish_idle(&mut session, &mut host);
    assert_eq!(
        session.variable(instance, variable).unwrap(),
        Value::Bool(true)
    );
    assert_eq!(host.tickets, vec![ticket]);
    assert!(host.cancelled.is_empty());
    assert!(session.scheduler.host_tickets.is_empty());
    assert!(session.debug_wait(&lease).is_err());
}

#[test]
fn readonly_query_event_preserves_exact_target_event_barrier_and_queued_input() {
    let mut ids = SequenceIdGenerator::new(105_140_000);
    let (program, variable, event, entry) = wait_counter(&mut ids);
    let (program, sites) = mapped_wait_program(&mut ids, program, entry);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    session.emit(instance, event, Default::default()).unwrap();
    let task = session.start(instance, entry, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().waiting, 1);
    assert_eq!(session.variable(instance, variable).unwrap(), Value::Int(1));
    let waiter = session
        .scheduler
        .waiters
        .iter()
        .find(|waiter| waiter.task == task)
        .unwrap();
    let barrier = waiter.barrier;
    assert_eq!(barrier, 1);
    session.emit(instance, event, Default::default()).unwrap();
    let lease = session
        .debug_pause(
            TaskHandle {
                instance,
                task,
                generation: 1,
            },
            73,
        )
        .unwrap();
    let before = query_observation(&session);
    assert_eq!(before.5, 1);
    let steps = session.scheduler.tasks[&task].vm.steps_used();
    for _ in 0..3 {
        let wait = session
            .debug_wait(&lease)
            .unwrap()
            .expect("real Event waiter must be observable");
        assert_eq!(wait.source.as_ref(), Some(&sites["wait"]));
        match wait.kind {
            DebugWaitKind::Event {
                event: observed_event,
                target,
                barrier: observed_barrier,
            } => {
                assert_eq!(observed_event, event);
                assert_eq!(target, instance);
                assert_eq!(observed_barrier, barrier);
            }
            kind => panic!("expected actual Event subscription, got {kind:?}"),
        }
        assert_eq!(query_observation(&session), before);
        assert_eq!(session.scheduler.tasks[&task].vm.steps_used(), steps);
        assert_eq!(session.scheduler.waiters.len(), 1);
        assert_eq!(session.debug_selection(), Some(lease.clone()));
        assert_eq!(session.variable(instance, variable).unwrap(), Value::Int(1));
    }
    session.tick(Duration::from_secs(9), &mut host).unwrap();
    assert_eq!(query_observation(&session), before);
    session
        .debug_control(&lease, DebugCommand::Continue, &mut host)
        .unwrap();
    finish_idle(&mut session, &mut host);
    assert_eq!(session.variable(instance, variable).unwrap(), Value::Int(3));
    assert!(session.scheduler.waiters.is_empty());
    assert!(session.debug_wait(&lease).is_err());
}

#[test]
fn readonly_query_call_chain_budget_failures_preserve_real_two_level_ancestry_and_vm() {
    let mut fixture = function_fixture_with_options(
        &mut SequenceIdGenerator::new(105_150_000),
        FixtureOptions {
            nested: true,
            ..Default::default()
        },
    );
    fixture.breakpoints(&[], &[], &["effect"]);
    fixture.start_caller(0);
    let lease = await_pause(&mut fixture.session, &mut fixture.host);
    let before = query_observation(&fixture.session);
    let snapshot = fixture
        .session
        .debug_frames(&lease, Default::default())
        .unwrap();
    let host_calls = fixture.host.calls.clone();
    let chain = fixture.session.debug_call_chain(&lease, 2).unwrap();
    assert_eq!(chain.len(), 2);
    for limit in [0, 1, fixture.session.execution_limits.depth + 1, usize::MAX] {
        assert_eq!(
            fixture
                .session
                .debug_call_chain(&lease, limit)
                .unwrap_err()
                .kind,
            RuntimeErrorKind::Budget
        );
        assert_eq!(query_observation(&fixture.session), before);
        assert_eq!(fixture.session.debug_selection(), Some(lease.clone()));
        assert_eq!(
            fixture
                .session
                .debug_frames(&lease, Default::default())
                .unwrap()
                .steps_used,
            snapshot.steps_used
        );
        assert_eq!(fixture.host.calls, host_calls);
        let fresh = fixture.session.debug_call_chain(&lease, 2).unwrap();
        for (actual, expected) in fresh.iter().zip(&chain) {
            assert_eq!(actual.caller, expected.caller);
            assert_eq!(actual.target, expected.target);
            assert_eq!(actual.ticket, expected.ticket);
            assert_eq!(actual.caller_effect, expected.caller_effect);
            assert_eq!(actual.kind, expected.kind);
        }
        assert_eq!(
            fixture
                .session
                .variable(fixture.callers[0], fixture.caller_result)
                .unwrap(),
            Value::Int(0)
        );
        assert!(fixture.host.values(fixture.leaf.unwrap()).is_empty());
    }
    let mut forged = lease.clone();
    forged.query_epoch += 1;
    assert!(fixture.session.debug_call_chain(&forged, 2).is_err());
    assert!(fixture.session.debug_wait(&forged).is_err());
    assert_eq!(query_observation(&fixture.session), before);
    assert!(fixture.session.debug_wait(&lease).unwrap().is_none());
    assert_eq!(fixture.session.debug_selection(), Some(lease));
    fixture.finish();
    fixture.assert_once(0);
}
