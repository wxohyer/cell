//! Bounded Host boundary regressions using the sole Runtime/Blueprint executor.
use crate::*;
use blueprint::*;
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
use std::{panic::AssertUnwindSafe, sync::Arc, time::Duration};

fn boundary_spec(operation: HostOperation) -> HostOperationSpec {
    match operation {
        HostOperation::UiGetValue | HostOperation::RuntimeLog | HostOperation::UiCreate => {
            HostOperationSpec {
                operation,
                version: 1,
                kind: operation.kind(),
                inputs: vec![],
                outputs: if operation == HostOperation::UiGetValue {
                    vec![HostParameter {
                        name: "value".into(),
                        ty: ValueType::Int,
                        object_kind: None,
                    }]
                } else {
                    vec![]
                },
            }
        }
        _ => builtin_operation_specs()
            .into_iter()
            .find(|spec| spec.operation == operation)
            .expect("a real builtin boundary operation"),
    }
}

#[derive(Default)]
struct BoundaryHost {
    query_calls: usize,
    command_calls: Vec<HostOperation>,
    task_calls: usize,
    enters: usize,
    leaves: usize,
    cancellations: Vec<(InvocationScope, HostTaskHandle)>,
    active_scope: Option<InvocationScope>,
    accepted: Option<(InvocationScope, HostTaskHandle)>,
    panic_enter_once: bool,
    panic_query_once: bool,
    panic_command_once: bool,
    panic_leave_after_task_once: bool,
    panic_cancel_once: bool,
}

impl HostDispatcher for BoundaryHost {
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        Some(boundary_spec(operation))
    }
    fn debug_step_enter(&mut self, scope: &InvocationScope) -> Result<(), String> {
        assert!(
            self.active_scope.is_none(),
            "debug Host entry must not nest"
        );
        self.enters += 1;
        self.active_scope = Some(*scope);
        if std::mem::take(&mut self.panic_enter_once) {
            panic!("P5 Host entry panic after acquiring its temporary scope");
        }
        Ok(())
    }
    fn debug_step_leave(&mut self, scope: &InvocationScope) {
        assert_eq!(self.active_scope, Some(*scope));
        self.leaves += 1;
        self.active_scope = None;
        if self.task_calls != 0 && std::mem::take(&mut self.panic_leave_after_task_once) {
            panic!("P5 Host leave panic after accepting task work");
        }
    }
    fn query(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        self.query_calls += 1;
        if std::mem::take(&mut self.panic_query_once) {
            panic!("P5 Host Query panic after dispatch");
        }
        Ok([("value".into(), Value::Int(7))].into())
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        operation: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        self.command_calls.push(operation);
        if std::mem::take(&mut self.panic_command_once) {
            panic!("P5 Host Command panic after dispatch");
        }
        Ok(Default::default())
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        assert!(
            self.accepted.is_none(),
            "accepted work must not be replayed"
        );
        self.task_calls += 1;
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.accepted = Some((*scope, ticket));
        Ok(ticket)
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.cancellations.push((*scope, ticket));
        if let Some(accepted) = self.accepted.take() {
            assert_eq!(accepted, (*scope, ticket));
        } else {
            // Runtime-owned public-call receipts are not external Host work.
            assert!(!self.panic_cancel_once);
        }
        if std::mem::take(&mut self.panic_cancel_once) {
            panic!("P5 cancellation panic after recording cancellation");
        }
    }
}

fn source_owner(ids: &mut SequenceIdGenerator) -> SourceOwner {
    SourceOwner {
        project: ids.generate::<OwnerId>().into_raw(),
        resource: ids.generate::<OwnerId>().into_raw(),
        definition: ids.generate(),
    }
}

fn add_entry(
    ids: &mut SequenceIdGenerator,
    program: &mut CompiledProgram,
    graph: Graph,
    key: EntryKey,
    inputs: Vec<EntryPort>,
) {
    let graph_id = ids.generate();
    for node in graph.nodes.values() {
        program.sources.nodes.insert(
            (graph_id, node.id.clone()),
            SourceLocation {
                owner: program.owner,
                graph: graph_id,
                node: Some(ids.generate()),
                pin: None,
                port: None,
            },
        );
        program
            .sources
            .debug_sources
            .insert((graph_id, node.id.clone()), DebugSourceKind::Authored);
    }
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs,
            outputs: vec![],
        },
    );
}

fn mount(
    session: &mut RunSession,
    host: &mut BoundaryHost,
    program: Arc<CompiledProgram>,
) -> InstanceHandle {
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let instance = session
        .register_instance(owner, program, Default::default(), host)
        .unwrap();
    session.mount_owner(owner, host).unwrap();
    instance
}

struct Fixture {
    session: RunSession,
    host: BoundaryHost,
    instance: InstanceHandle,
    foreign: InstanceHandle,
    variable: VariableId,
    task: TaskId,
    lease: DebugTaskLease,
}

impl Fixture {
    fn paused(operation: HostOperation) -> Self {
        let mut ids = SequenceIdGenerator::new(98_590_000);
        let mut program = CompiledProgram::new(source_owner(&mut ids));
        let variable = ids.generate();
        program
            .variables
            .insert(variable, (ValueType::Int, Value::Int(0)));
        let spec = boundary_spec(operation);
        program.required_specs.push(spec.clone());
        let mut graph = Graph::new();
        graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        let inputs = spec
            .inputs
            .iter()
            .map(|port| (port.name.clone(), port.ty.clone()))
            .collect();
        let outputs = spec
            .outputs
            .iter()
            .map(|port| (port.name.clone(), port.ty.clone()))
            .collect();
        let kind = match spec.kind {
            HostOperationKind::Query => NodeKind::HostQuery {
                operation,
                inputs,
                outputs,
            },
            HostOperationKind::Command => NodeKind::HostCommand {
                operation,
                inputs,
                outputs,
            },
            HostOperationKind::Task => NodeKind::HostTask {
                operation,
                inputs,
                outputs,
            },
        };
        graph.add_node(Node::new("effect", kind));
        if spec.kind == HostOperationKind::Query {
            graph.add_node(Node::new(
                "set",
                NodeKind::SetVariable {
                    variable,
                    ty: ValueType::Int,
                },
            ));
            graph.connect("effect", "value", "set", "value").unwrap();
            graph.connect_execution("begin", "then", "set").unwrap();
        } else {
            graph.connect_execution("begin", "then", "effect").unwrap();
        }
        let key = EntryKey::Task(ids.generate());
        add_entry(&mut ids, &mut program, graph, key, vec![]);
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        session
            .set_debug_capture_policy(DebugCapturePolicy::editor(), Default::default())
            .unwrap();
        let mut host = BoundaryHost::default();
        let program = Arc::new(program);
        let instance = mount(&mut session, &mut host, program.clone());
        let foreign = mount(&mut session, &mut host, program);
        session
            .set_debug_policy(
                instance,
                DebugPolicy {
                    stop_on_entry: true,
                    granularity: DebugGranularity::Node,
                    ..Default::default()
                },
            )
            .unwrap();
        let task = session.start(instance, key, Default::default()).unwrap();
        session.tick(Duration::ZERO, &mut host).unwrap();
        let lease = session.debug_selection().expect("real stop-on-entry pause");
        assert_eq!(lease.scope.task, task);
        Self {
            session,
            host,
            instance,
            foreign,
            variable,
            task,
            lease,
        }
    }

    fn advance_to_terminal(&mut self) -> DebugAdvanceReport {
        let mut lease = self.session.debug_selection().expect("selected real VM");
        for _ in 0..64 {
            let report = if lease.core_pause_generation.is_some() {
                self.session.debug_control_with_granularity(
                    &lease,
                    DebugCommand::StepInto,
                    DebugGranularity::Node,
                    &mut self.host,
                )
            } else {
                self.session.debug_advance(&lease, &mut self.host)
            }
            .expect("a Host panic must become a bounded Runtime outcome");
            if matches!(
                report.state,
                DebugTargetState::Faulted | DebugTargetState::Completed
            ) {
                return report;
            }
            assert!(report.install.is_none());
            lease = report
                .lease
                .expect("nonterminal selected VM remains leased");
        }
        panic!("Host boundary fixture exceeded 64 debug advances");
    }

    fn assert_retired_once(&mut self, report: DebugAdvanceReport) {
        assert!(matches!(report.state, DebugTargetState::Faulted));
        assert!(report.lease.is_none());
        assert!(report.install.is_none());
        assert!(self.session.debug_selection().is_none());
        assert!(self.session.debug.stepping.is_none());
        assert!(self.session.inflight_allocation.is_none());
        assert!(self.host.active_scope.is_none());
        assert!(!self.session.scheduler.tasks.contains_key(&self.task));
        assert!(
            !self
                .session
                .scheduler
                .active
                .values()
                .any(|task| *task == self.task)
        );
        assert!(
            !self
                .session
                .scheduler
                .host_tickets
                .values()
                .any(|task| *task == self.task)
        );
        assert!(
            !self
                .session
                .scheduler
                .ready
                .values()
                .flatten()
                .any(|work| work.task == self.task)
        );
        assert_eq!(self.session.observe().tasks, 0);
        let history = self.session.debug_history(8).unwrap();
        assert_eq!(history.len(), 1, "exactly one pre-cleanup terminal capture");
        assert_eq!(history[0].lease.scope, self.lease.scope);
        assert!(matches!(history[0].state, DebugTargetState::Faulted));
        let fault = self
            .session
            .debug_history_fault(&history[0].lease, Default::default())
            .unwrap();
        assert!(fault.message.contains("panicked"));
        assert!(
            !fault.frames.is_empty(),
            "capture real frames before cancellation"
        );
        let rejected = self.session.debug_advance(&self.lease, &mut self.host);
        assert!(
            rejected.is_err(),
            "retired debug lease must never replay work"
        );
        let counts = (
            self.host.query_calls,
            self.host.command_calls.len(),
            self.host.task_calls,
            self.host.cancellations.len(),
        );
        self.session.resume().unwrap();
        for _ in 0..2 {
            self.session.tick(Duration::ZERO, &mut self.host).unwrap();
        }
        assert_eq!(
            (
                self.host.query_calls,
                self.host.command_calls.len(),
                self.host.task_calls,
                self.host.cancellations.len()
            ),
            counts
        );
        assert_eq!(self.session.debug_history(8).unwrap().len(), 1);
    }
}

fn effect_call(scope: InvocationScope) -> EffectCallId {
    EffectCallId {
        invocation: scope.invocation,
        frame: SystemIdGenerator.generate(),
        node: "direct-boundary".into(),
        ordinal: 1,
    }
}

#[test]
fn paused_bridge_denies_foreign_scope_and_allows_only_exact_selected_scope() {
    let mut fixture = Fixture::paused(HostOperation::UiGetValue);
    let selected = fixture.lease.scope;
    let mut foreign = selected;
    foreign.owner = fixture.foreign.owner;
    foreign.instance = fixture.foreign;
    foreign.task = SystemIdGenerator.generate();
    foreign.invocation = SystemIdGenerator.generate();
    let mut wrong_invocation = selected;
    wrong_invocation.invocation = SystemIdGenerator.generate();
    let mut wrong_task = selected;
    wrong_task.task = SystemIdGenerator.generate();
    {
        let mut bridge = crate::bridge::RuntimeHost {
            session: &mut fixture.session,
            dispatcher: &mut fixture.host,
        };
        assert!(
            bridge
                .query(
                    &selected,
                    &effect_call(selected),
                    HostOperation::UiGetValue,
                    Default::default()
                )
                .is_err()
        );
    }
    fixture.session.debug.stepping = Some(selected);
    for scope in [foreign, wrong_invocation, wrong_task] {
        let call = effect_call(scope);
        let mut bridge = crate::bridge::RuntimeHost {
            session: &mut fixture.session,
            dispatcher: &mut fixture.host,
        };
        assert!(
            bridge
                .query(&scope, &call, HostOperation::UiGetValue, Default::default())
                .is_err()
        );
        assert!(
            bridge
                .command(&scope, &call, HostOperation::RuntimeLog, Default::default())
                .is_err()
        );
        assert!(
            bridge
                .begin_task(&scope, &call, HostOperation::UiCreate, Default::default())
                .is_err()
        );
        assert!(
            bridge
                .variable_set(&scope, fixture.variable, Value::Int(9))
                .is_err()
        );
        assert!(bridge.self_value(&scope).is_err());
    }
    assert_eq!(
        (
            fixture.host.query_calls,
            fixture.host.command_calls.len(),
            fixture.host.task_calls
        ),
        (0, 0, 0)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.instance, fixture.variable)
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.foreign, fixture.variable)
            .unwrap(),
        Value::Int(0)
    );
    let call = effect_call(selected);
    {
        let mut bridge = crate::bridge::RuntimeHost {
            session: &mut fixture.session,
            dispatcher: &mut fixture.host,
        };
        assert_eq!(
            bridge
                .query(
                    &selected,
                    &call,
                    HostOperation::UiGetValue,
                    Default::default()
                )
                .unwrap()["value"],
            Value::Int(7)
        );
        bridge
            .command(
                &selected,
                &call,
                HostOperation::RuntimeLog,
                Default::default(),
            )
            .unwrap();
        let ticket = bridge
            .begin_task(
                &selected,
                &call,
                HostOperation::UiCreate,
                Default::default(),
            )
            .unwrap();
        assert_eq!(ticket.instance, selected.instance);
        bridge.cancel_task(&selected, ticket);
    }
    fixture.session.debug.stepping = None;
    let mut bridge = crate::bridge::RuntimeHost {
        session: &mut fixture.session,
        dispatcher: &mut fixture.host,
    };
    assert!(
        bridge
            .query(
                &selected,
                &call,
                HostOperation::UiGetValue,
                Default::default()
            )
            .is_err()
    );
    assert_eq!(
        (
            fixture.host.query_calls,
            fixture.host.command_calls.len(),
            fixture.host.task_calls,
            fixture.host.cancellations.len()
        ),
        (1, 1, 1, 1)
    );
}

#[test]
fn public_function_lifecycle_commands_are_rejected_before_dispatch() {
    for (operation, child_kind) in [
        (HostOperation::SceneDestroyPrefab, OwnerKind::Prefab),
        (HostOperation::BlueprintStart, OwnerKind::Blueprint),
        (HostOperation::BlueprintClose, OwnerKind::Blueprint),
    ] {
        assert_public_function_rejects_lifecycle_command(operation, child_kind);
    }
}

fn assert_public_function_rejects_lifecycle_command(
    operation: HostOperation,
    child_kind: OwnerKind,
) {
    let mut ids = SequenceIdGenerator::new(98_591_000);
    let mut host = BoundaryHost::default();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = source_owner(&mut ids);
    let export = ids.generate();
    let import = ids.generate();
    let argument: PortId = ids.generate();
    let signature = PublicInterfaceSignature {
        declaration_source: None,
        required_types: vec![],
        required_import_types: vec![],
        required_library_types: vec![],
        qualified: QualifiedInterface {
            project: owner.project,
            owner_asset: owner.resource,
            definition: owner.definition,
            export,
        },
        kind: InterfaceKind::Function,
        inputs: vec![PortDeclaration {
            id: argument,
            name: "child".into(),
            data_type: PinType::Handle,
        }],
        outputs: vec![],
    };
    let resource = FrozenResourceRef {
        project: owner.project,
        resource: owner.resource,
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    session.freeze_resources(vec![resource]).unwrap();
    let mut target = CompiledProgram::new(owner);
    let spec = boundary_spec(operation);
    assert_eq!(spec.kind, HostOperationKind::Command);
    assert_eq!(spec.inputs.len(), 1);
    assert_eq!(spec.inputs[0].ty, ValueType::Handle);
    assert!(spec.outputs.is_empty());
    target.required_specs.push(spec.clone());
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "argument",
        NodeKind::Input {
            name: argument.to_string(),
            ty: ValueType::Handle,
        },
    ));
    graph.add_node(Node::new(
        "lifecycle",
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
        .connect("argument", "out", "lifecycle", &spec.inputs[0].name)
        .unwrap();
    graph
        .connect_execution("begin", "then", "lifecycle")
        .unwrap();
    let target_key = EntryKey::Function(export);
    add_entry(
        &mut ids,
        &mut target,
        graph,
        target_key,
        vec![EntryPort {
            id: argument,
            name: "child".into(),
            ty: ValueType::Handle,
        }],
    );
    target.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Entry { entry: target_key },
        },
    );
    let target_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let target = session
        .register_instance(target_owner, Arc::new(target), Default::default(), &host)
        .unwrap();
    session.attach_source_resource(target, resource).unwrap();
    session.mount_owner(target_owner, &mut host).unwrap();
    let child = session
        .create_owner(child_kind, Some(target.owner))
        .unwrap();
    session.mount_owner(child, &mut host).unwrap();
    let mut caller = CompiledProgram::new(source_owner(&mut ids));
    caller.imports.insert(
        import,
        CompiledInterfaceImport {
            resource,
            signature,
        },
    );
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "target",
        NodeKind::Const {
            value: Value::Handle(RuntimeHandle::Instance(target)),
        },
    ));
    graph.add_node(Node::new(
        "child",
        NodeKind::Const {
            value: Value::Handle(RuntimeHandle::Owner(child)),
        },
    ));
    graph.add_node(Node::new(
        "call",
        NodeKind::PublicCall {
            import,
            inputs: [
                ("target".into(), ValueType::Handle),
                (argument.to_string(), ValueType::Handle),
            ]
            .into(),
            outputs: Default::default(),
        },
    ));
    graph.connect("target", "out", "call", "target").unwrap();
    graph
        .connect("child", "out", "call", &argument.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "call").unwrap();
    let key = EntryKey::Task(ids.generate());
    add_entry(&mut ids, &mut caller, graph, key, vec![]);
    let caller = mount(&mut session, &mut host, Arc::new(caller));
    session.start(caller, key, Default::default()).unwrap();
    for _ in 0..64 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if session.observe().tasks == 0 {
            break;
        }
    }
    assert_eq!(
        session.observe().tasks,
        0,
        "public failure receipt must retire its caller"
    );
    assert!(session.observe_public_calls().is_empty());
    assert!(
        session.observe().diagnostics.iter().any(|error| {
            error
                .message
                .contains("public synchronous function cannot queue a lifecycle boundary")
        }),
        "missing lifecycle rejection for {operation:?}"
    );
    assert!(host.command_calls.is_empty());
    assert_eq!(host.task_calls, 0);
    assert!(session.validate_handle(RuntimeHandle::Owner(child)).is_ok());
}

#[test]
fn synchronous_cleanup_lifecycle_commands_are_rejected_before_dispatch() {
    let mut fixture = Fixture::paused(HostOperation::RuntimeLog);
    let scope = fixture.lease.scope;
    fixture.session.cleanup_owner = Some(scope.owner);
    let mut bridge = crate::bridge::RuntimeHost {
        session: &mut fixture.session,
        dispatcher: &mut fixture.host,
    };
    let call = effect_call(scope);
    for operation in [
        HostOperation::SceneDestroyPrefab,
        HostOperation::BlueprintStart,
        HostOperation::BlueprintClose,
    ] {
        let args = [(
            boundary_spec(operation).inputs[0].name.clone(),
            Value::Handle(RuntimeHandle::Owner(scope.owner)),
        )]
        .into();
        let error = bridge.command(&scope, &call, operation, args).unwrap_err();
        assert!(error.contains("lifecycle operations cannot recurse during synchronous cleanup"));
    }
    assert!(
        bridge
            .begin_task(&scope, &call, HostOperation::UiCreate, Default::default())
            .is_err()
    );
    bridge
        .command(&scope, &call, HostOperation::RuntimeLog, Default::default())
        .unwrap();
    fixture.session.cleanup_owner = None;
    assert_eq!(fixture.host.command_calls, vec![HostOperation::RuntimeLog]);
    assert_eq!(fixture.host.task_calls, 0);
    assert!(fixture.session.debug.stepping.is_none());
}

#[test]
fn accepted_host_task_leave_and_cancel_panics_retire_once_without_replay() {
    let mut fixture = Fixture::paused(HostOperation::UiCreate);
    fixture.host.panic_leave_after_task_once = true;
    fixture.host.panic_cancel_once = true;
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| fixture.advance_to_terminal()));
    let report = result.expect("leave and cancellation panics must not escape debug_advance");
    assert_eq!(fixture.host.task_calls, 1);
    assert_eq!(
        fixture.host.cancellations.len(),
        1,
        "unknown cancellation outcome must not be retried"
    );
    assert_eq!(fixture.host.cancellations[0].0, fixture.lease.scope);
    assert!(fixture.host.accepted.is_none());
    assert!(!fixture.host.panic_leave_after_task_once);
    assert!(!fixture.host.panic_cancel_once);
    fixture.assert_retired_once(report);
}

#[test]
fn selected_query_and_command_panics_capture_once_and_never_replay() {
    for operation in [HostOperation::UiGetValue, HostOperation::RuntimeLog] {
        let mut fixture = Fixture::paused(operation);
        fixture.host.panic_query_once = operation == HostOperation::UiGetValue;
        fixture.host.panic_command_once = operation == HostOperation::RuntimeLog;
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| fixture.advance_to_terminal()));
        let report = result.expect("a selected Host panic must not escape debug_advance");
        assert_eq!(
            fixture.host.query_calls,
            usize::from(operation == HostOperation::UiGetValue)
        );
        assert_eq!(
            fixture.host.command_calls.len(),
            usize::from(operation == HostOperation::RuntimeLog)
        );
        assert_eq!(fixture.host.task_calls, 0);
        assert!(fixture.host.cancellations.is_empty());
        assert_eq!(
            fixture
                .session
                .variable(fixture.instance, fixture.variable)
                .unwrap(),
            Value::Int(0)
        );
        fixture.assert_retired_once(report);
    }
}

#[test]
fn debug_enter_panic_releases_partial_scope_and_retries_before_any_effect() {
    let mut fixture = Fixture::paused(HostOperation::RuntimeLog);
    fixture.host.panic_enter_once = true;
    let error = fixture
        .session
        .debug_control_with_granularity(
            &fixture.lease,
            DebugCommand::StepInto,
            DebugGranularity::Node,
            &mut fixture.host,
        )
        .unwrap_err();
    assert!(error.message.contains("entry panicked"));
    assert!(fixture.host.active_scope.is_none());
    assert!(fixture.session.debug.stepping.is_none());
    assert!(fixture.session.inflight_allocation.is_none());
    assert_eq!((fixture.host.enters, fixture.host.leaves), (1, 1));
    assert!(fixture.host.command_calls.is_empty());
    assert!(fixture.host.cancellations.is_empty());
    assert!(fixture.session.scheduler.tasks.contains_key(&fixture.task));
    assert!(fixture.session.debug_history(8).unwrap().is_empty());
    let report = fixture.advance_to_terminal();
    assert!(matches!(report.state, DebugTargetState::Completed));
    assert_eq!(fixture.host.command_calls, vec![HostOperation::RuntimeLog]);
    assert!(fixture.session.debug_selection().is_none());
    assert!(fixture.session.debug.stepping.is_none());
    assert!(fixture.session.inflight_allocation.is_none());
}
