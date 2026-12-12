use super::*;
use blueprint::*;
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[path = "tests/completed_accounting.rs"]
mod completed_accounting;

fn owner(ids: &mut SequenceIdGenerator) -> SourceOwner {
    SourceOwner {
        project: ids.generate::<OwnerId>().into_raw(),
        resource: ids.generate::<OwnerId>().into_raw(),
        definition: ids.generate(),
    }
}
fn entry(
    ids: &mut SequenceIdGenerator,
    program: &mut CompiledProgram,
    graph: Graph,
    node: &str,
) -> EntryKey {
    let id = ids.generate();
    let key = EntryKey::Task(ids.generate());
    program.graphs.insert(id, Arc::new(graph));
    program.entries.insert(
        key,
        CompiledEntry {
            graph: id,
            node: node.into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    key
}
fn counter(ids: &mut SequenceIdGenerator) -> (Arc<CompiledProgram>, VariableId, EventId, EntryKey) {
    let mut program = CompiledProgram::new(owner(ids));
    let variable = ids.generate();
    let event = ids.generate();
    program
        .variables
        .insert(variable, (ValueType::Int, Value::Int(0)));
    program.event_schemas.insert(event, vec![]);
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "get",
        NodeKind::GetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Int(1),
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
    graph.connect("get", "out", "add", "lhs").unwrap();
    graph.connect("one", "out", "add", "rhs").unwrap();
    graph.connect("add", "sum", "set", "value").unwrap();
    graph.connect_execution("begin", "then", "set").unwrap();
    let key = entry(ids, &mut program, graph, "begin");
    program.handlers.push(CompiledHandler {
        event,
        entry: key,
        order: 0,
        host_event: "counter".into(),
        target: None,
    });
    (Arc::new(program), variable, event, key)
}
fn instance(
    session: &mut RunSession,
    host: &mut dyn HostDispatcher,
    kind: OwnerKind,
    program: Arc<CompiledProgram>,
) -> InstanceHandle {
    let owner = session.create_owner(kind, None).unwrap();
    let instance = session
        .register_instance(owner, program, Default::default(), host)
        .unwrap();
    session.mount_owner(owner, host).unwrap();
    instance
}
fn drain(session: &mut RunSession, host: &mut dyn HostDispatcher) {
    for _ in 0..1000 {
        session.tick(Duration::ZERO, host).unwrap();
        if session.observe().tasks == 0 && session.observe().queued_events == 0 {
            break;
        }
    }
}

#[test]
fn fifo_same_events_are_not_overwritten_and_two_instances_have_independent_variables() {
    let mut ids = SequenceIdGenerator::new(71_000_000);
    let (program, var, event, _) = counter(&mut ids);
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, program);
    for _ in 0..3 {
        session.emit(a, event, Default::default()).unwrap();
    }
    drain(&mut session, &mut host);
    assert_eq!(session.variable(a, var).unwrap(), Value::Int(3));
    assert_eq!(session.variable(b, var).unwrap(), Value::Int(0));
    assert!(session.observe().diagnostics.is_empty());
}

#[test]
fn do_once_remembers_each_instance_across_events_and_resets_without_firing() {
    let mut ids = SequenceIdGenerator::new(71_010_000);
    let (mut program, count, event, enter) = counter(&mut ids);
    let code = Arc::make_mut(&mut program);
    let graph_id = code.entries[&enter].graph;
    let graph = Arc::make_mut(code.graphs.get_mut(&graph_id).unwrap());
    graph.add_node(Node::new(
        "once",
        NodeKind::FlowControl(FlowControl::DoOnce),
    ));
    graph.add_node(Node::new("reset", NodeKind::BeginPlay));
    graph.connect_execution("begin", "then", "once").unwrap();
    graph.connect_execution("once", "completed", "set").unwrap();
    graph
        .connect_execution_pin("reset", "then", "once", "reset")
        .unwrap();
    let reset = EntryKey::Task(ids.generate());
    code.entries.insert(
        reset,
        CompiledEntry {
            graph: graph_id,
            node: "reset".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );

    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, program);
    for target in [a, a, b] {
        session.emit(target, event, Default::default()).unwrap();
        drain(&mut session, &mut host);
    }
    assert_eq!(session.variable(a, count).unwrap(), Value::Int(1));
    assert_eq!(session.variable(b, count).unwrap(), Value::Int(1));

    session.start(a, reset, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(session.variable(a, count).unwrap(), Value::Int(1));
    for target in [a, b] {
        session.emit(target, event, Default::default()).unwrap();
        drain(&mut session, &mut host);
    }
    assert_eq!(session.variable(a, count).unwrap(), Value::Int(2));
    assert_eq!(session.variable(b, count).unwrap(), Value::Int(1));
    assert!(session.observe().diagnostics.is_empty());
}

#[test]
fn tiny_slices_keep_owner_sync_segment_and_are_fair_to_other_owners() {
    let mut ids = SequenceIdGenerator::new(71_100_000);
    let (program, var, event, _) = counter(&mut ids);
    let mut host = NullHost;
    let limits = RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, program);
    for _ in 0..3 {
        session.emit(a, event, Default::default()).unwrap();
    }
    session.emit(b, event, Default::default()).unwrap();
    let mut fair = false;
    for _ in 0..200 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        fair |= session.variable(b, var).unwrap() == Value::Int(1)
            && session.variable(a, var).unwrap() != Value::Int(3);
    }
    assert!(fair);
    assert_eq!(session.variable(a, var).unwrap(), Value::Int(3));
    assert_eq!(session.variable(b, var).unwrap(), Value::Int(1));
}

#[test]
fn static_owners_keep_run_alive_and_source_staleness_does_not_stop() {
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let ui = session.create_owner(OwnerKind::Ui, None).unwrap();
    session.mount_owner(ui, &mut host).unwrap();
    session.seal_external_sources();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().state, RunState::Running);
    session.mark_source_stale();
    assert_eq!(session.observe().state, RunState::Running);
    session.destroy_owner(ui, &mut host).unwrap();
    assert_eq!(session.observe().state, RunState::Completed);
    assert!(session.validate_handle(RuntimeHandle::Owner(ui)).is_err());
}

#[test]
fn pure_main_completes_when_no_tasks_or_external_sources_remain() {
    let mut ids = SequenceIdGenerator::new(71_200_000);
    let (program, var, _, key) = counter(&mut ids);
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let a = instance(&mut session, &mut host, OwnerKind::Application, program);
    session.start(a, key, Default::default()).unwrap();
    session.seal_external_sources();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.variable(a, var).unwrap(), Value::Int(1));
    assert_eq!(session.observe().state, RunState::Completed);
}

fn delay_program(ids: &mut SequenceIdGenerator) -> (Arc<CompiledProgram>, VariableId, EntryKey) {
    let mut p = CompiledProgram::new(owner(ids));
    let variable = ids.generate();
    p.variables
        .insert(variable, (ValueType::Int, Value::Int(0)));
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "duration",
        NodeKind::Const {
            value: Value::Float(1.),
        },
    ));
    g.add_node(Node::new("delay", NodeKind::Delay));
    g.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    g.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    g.connect("duration", "out", "delay", "duration").unwrap();
    g.connect("one", "out", "set", "value").unwrap();
    g.connect_execution("begin", "then", "delay").unwrap();
    g.connect_execution("delay", "completed", "set").unwrap();
    let e = entry(ids, &mut p, g, "begin");
    (Arc::new(p), variable, e)
}

#[test]
fn delay_pauses_active_time_and_destroy_removes_timer_and_stale_handles() {
    let mut ids = SequenceIdGenerator::new(71_300_000);
    let (p, var, e) = delay_program(&mut ids);
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let a = instance(&mut session, &mut host, OwnerKind::Ui, p.clone());
    session.start(a, e, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().waiting, 1);
    session.pause().unwrap();
    session.tick(Duration::from_secs(5), &mut host).unwrap();
    assert_eq!(session.observe().active_time, Duration::ZERO);
    session.resume().unwrap();
    session.tick(Duration::from_secs(1), &mut host).unwrap();
    assert_eq!(session.variable(a, var).unwrap(), Value::Int(1));
    let b = instance(&mut session, &mut host, OwnerKind::Ui, p);
    session.start(b, e, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    session.destroy_owner(b.owner, &mut host).unwrap();
    session.tick(Duration::from_secs(10), &mut host).unwrap();
    assert!(session.variable(b, var).is_err());
    assert_eq!(session.observe().waiting, 0);
}

fn wait_counter(
    ids: &mut SequenceIdGenerator,
) -> (Arc<CompiledProgram>, VariableId, EventId, EntryKey) {
    let (p, var, event, _) = counter(ids);
    let mut p = (*p).clone();
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "wait",
        NodeKind::WaitEvent {
            event,
            outputs: Default::default(),
        },
    ));
    g.add_node(Node::new(
        "get",
        NodeKind::GetVariable {
            variable: var,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable: var,
            ty: ValueType::Int,
        },
    ));
    g.connect("get", "out", "add", "lhs").unwrap();
    g.connect("one", "out", "add", "rhs").unwrap();
    g.connect("add", "sum", "set", "value").unwrap();
    g.connect_execution("begin", "then", "wait").unwrap();
    g.connect_execution("wait", "completed", "set").unwrap();
    let key = entry(ids, &mut p, g, "begin");
    (Arc::new(p), var, event, key)
}

#[test]
fn broadcast_waiters_and_handler_receive_each_event_in_stable_order() {
    let mut ids = SequenceIdGenerator::new(71_400_000);
    let (p, var, event, wait) = wait_counter(&mut ids);
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let a = instance(&mut session, &mut host, OwnerKind::Ui, p);
    session.start(a, wait, Default::default()).unwrap();
    session.start(a, wait, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().waiting, 2);
    session.emit(a, event, Default::default()).unwrap();
    session.emit(a, event, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(session.variable(a, var).unwrap(), Value::Int(4));
    assert_eq!(session.observe().waiting, 0);
}

#[test]
fn waiter_does_not_replay_prequeued_event_and_fanout_is_not_partial() {
    let mut ids = SequenceIdGenerator::new(71_500_000);
    let (p, var, event, wait) = wait_counter(&mut ids);
    let mut host = NullHost;
    let limits = RunLimits {
        events_per_tick: 1,
        ..Default::default()
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let a = instance(&mut session, &mut host, OwnerKind::Ui, p.clone());
    session.start(a, wait, Default::default()).unwrap();
    session.emit(a, event, Default::default()).unwrap();
    session.emit(a, event, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().waiting, 1);
    assert_eq!(session.variable(a, var).unwrap(), Value::Int(2));
    session.emit(a, event, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(session.variable(a, var).unwrap(), Value::Int(4));
    let limits = RunLimits {
        ready_items: 2,
        ..Default::default()
    };
    let mut s = RunSession::new(limits, Default::default()).unwrap();
    let b = instance(&mut s, &mut host, OwnerKind::Ui, p);
    s.start(b, wait, Default::default()).unwrap();
    s.start(b, wait, Default::default()).unwrap();
    s.tick(Duration::ZERO, &mut host).unwrap();
    s.emit(b, event, Default::default()).unwrap();
    s.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(s.instances[&b.instance].get(var).unwrap(), Value::Int(0));
    assert!(s.variable(b, var).is_err());
    assert_eq!(s.observe().waiting, 0);
    assert_eq!(s.observe().ready_items, 0);
    assert_eq!(s.observe().diagnostics[0].kind, RuntimeErrorKind::Budget);
}

#[test]
fn generational_objects_and_binding_defaults_never_alias_wrong_author_target() {
    let mut ids = SequenceIdGenerator::new(71_600_000);
    let mut p = CompiledProgram::new(owner(&mut ids));
    let binding = ids.generate();
    let variable = ids.generate();
    let object = ids.generate::<OwnerId>().into_raw();
    let source = LocalSource {
        owner: p.owner,
        kind: ObjectKind::UiWidget,
        object,
    };
    p.bindings.insert(binding, CompiledBinding::Local(source));
    p.variable_bindings.insert(variable, binding);
    p.variables
        .insert(variable, (ValueType::Handle, Value::None));
    let mut s = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let owner = s.create_owner(OwnerKind::Ui, None).unwrap();
    let wrong = s.register_object(owner, ObjectKind::UiWidget).unwrap();
    assert!(
        s.register_instance_with_bindings(
            owner,
            Arc::new(p.clone()),
            Default::default(),
            BTreeMap::from([(binding, Value::Handle(RuntimeHandle::Object(wrong)))]),
            &host
        )
        .is_err()
    );
    let object = s.register_local_object(owner, source).unwrap();
    let a = s
        .register_instance_with_bindings(
            owner,
            Arc::new(p),
            Default::default(),
            BTreeMap::from([(binding, Value::Handle(RuntimeHandle::Object(object)))]),
            &host,
        )
        .unwrap();
    s.mount_owner(owner, &mut host).unwrap();
    assert_eq!(
        s.variable(a, variable).unwrap(),
        Value::Handle(RuntimeHandle::Object(object))
    );
    s.destroy_owner(owner, &mut host).unwrap();
    assert!(s.validate_handle(RuntimeHandle::Object(object)).is_err());
    let other = s.create_owner(OwnerKind::Ui, None).unwrap();
    assert_ne!(other.owner, owner.owner);
}

#[derive(Default)]
struct FakeTasks {
    tickets: Vec<HostTaskHandle>,
    cancelled: Vec<HostTaskHandle>,
}
fn task_spec() -> HostOperationSpec {
    HostOperationSpec {
        operation: HostOperation::UiCreate,
        version: 1,
        kind: HostOperationKind::Task,
        inputs: vec![],
        outputs: vec![HostParameter {
            name: "ok".into(),
            ty: ValueType::Bool,
            object_kind: None,
        }],
    }
}
impl HostDispatcher for FakeTasks {
    fn operation_spec(&self, op: HostOperation) -> Option<HostOperationSpec> {
        (op == HostOperation::UiCreate).then(task_spec)
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        };
        self.tickets.push(ticket);
        Ok(ticket)
    }
    fn cancel_task(&mut self, _: &InvocationScope, ticket: HostTaskHandle) {
        self.cancelled.push(ticket);
    }
}
fn host_task_program(
    ids: &mut SequenceIdGenerator,
) -> (Arc<CompiledProgram>, VariableId, EntryKey) {
    let mut p = CompiledProgram::new(owner(ids));
    let variable = ids.generate();
    p.variables
        .insert(variable, (ValueType::Bool, Value::Bool(false)));
    p.required_specs.push(task_spec());
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "host",
        NodeKind::HostTask {
            operation: HostOperation::UiCreate,
            inputs: Default::default(),
            outputs: BTreeMap::from([("ok".into(), ValueType::Bool)]),
        },
    ));
    g.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Bool,
        },
    ));
    g.connect("host", "ok", "set", "value").unwrap();
    g.connect_execution("begin", "then", "host").unwrap();
    g.connect_execution("host", "completed", "set").unwrap();
    let e = entry(ids, &mut p, g, "begin");
    (Arc::new(p), variable, e)
}

#[test]
fn host_completion_is_single_use_held_during_pause_and_late_results_cannot_resurrect() {
    let mut ids = SequenceIdGenerator::new(71_700_000);
    let (p, var, e) = host_task_program(&mut ids);
    let mut host = FakeTasks::default();
    let mut s = RunSession::new(Default::default(), Default::default()).unwrap();
    let a = instance(&mut s, &mut host, OwnerKind::Ui, p.clone());
    s.start(a, e, Default::default()).unwrap();
    s.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.tickets[0];
    assert_eq!(s.observe().waiting, 1);
    s.pause().unwrap();
    s.complete_host_task(
        ticket,
        Ok(BTreeMap::from([("ok".into(), Value::Bool(true))])),
    )
    .unwrap();
    assert!(
        s.complete_host_task(ticket, Ok(Default::default()))
            .is_err()
    );
    s.tick(Duration::from_secs(5), &mut host).unwrap();
    assert_eq!(s.variable(a, var).unwrap(), Value::Bool(false));
    s.resume().unwrap();
    s.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(s.variable(a, var).unwrap(), Value::Bool(true));
    assert_eq!(host.tickets.len(), 1);
    let b = instance(&mut s, &mut host, OwnerKind::Ui, p);
    s.start(b, e, Default::default()).unwrap();
    s.tick(Duration::ZERO, &mut host).unwrap();
    let late = host.tickets[1];
    s.destroy_owner(b.owner, &mut host).unwrap();
    assert!(host.cancelled.contains(&late));
    assert!(s.complete_host_task(late, Ok(Default::default())).is_err());
    assert_eq!(s.observe().waiting, 0);
}

#[test]
fn unsupported_specs_and_capacity_failures_do_not_publish_half_instances_or_mounts() {
    let mut ids = SequenceIdGenerator::new(71_800_000);
    let (p, _, _) = host_task_program(&mut ids);
    let mut host = NullHost;
    let limits = RunLimits {
        owners: 1,
        ..Default::default()
    };
    let mut s = RunSession::new(limits, Default::default()).unwrap();
    let o = s.create_owner(OwnerKind::Ui, None).unwrap();
    assert!(
        s.register_instance(o, p, Default::default(), &host)
            .is_err()
    );
    assert_eq!(s.observe().instances, 0);
    s.mount_owner(o, &mut host).unwrap();
    assert!(s.create_owner(OwnerKind::Ui, None).is_err());
    let object = s.register_object(o, ObjectKind::UiWidget).unwrap();
    let mut wrong = object;
    wrong.generation += 1;
    assert!(s.validate_handle(RuntimeHandle::Object(wrong)).is_err());
    assert!(s.validate_handle(RuntimeHandle::Object(object)).is_ok());
}

#[test]
fn explicit_prepare_establishes_context_once_before_candidate_and_mount() {
    #[derive(Default)]
    struct Host {
        stages: Vec<&'static str>,
    }
    impl HostDispatcher for Host {
        fn prepare_owner(
            &mut self,
            _: OwnerHandle,
            _: OwnerKind,
            _: Option<OwnerHandle>,
        ) -> Result<(), String> {
            self.stages.push("prepare");
            Ok(())
        }
        fn mount_owner(&mut self, _: OwnerHandle) -> Result<(), String> {
            assert_eq!(self.stages, ["prepare", "candidate"]);
            self.stages.push("mount");
            Ok(())
        }
    }
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Scene, None).unwrap();
    let mut host = Host::default();
    session.prepare_owner(owner, &mut host).unwrap();
    session.prepare_owner(owner, &mut host).unwrap();
    assert_eq!(session.observe().state, RunState::Preparing);
    assert!(session.owners.records[&owner.owner].prepared);
    host.stages.push("candidate");
    session
        .register_object(owner, ObjectKind::SceneInstance)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    session.prepare_owner(owner, &mut host).unwrap();
    assert_eq!(host.stages, ["prepare", "candidate", "mount"]);
    assert_eq!(session.observe().state, RunState::Running);
}

#[test]
fn failed_prepare_retires_candidate_tree_and_invalidates_every_handle() {
    #[derive(Default)]
    struct Host {
        prepared: usize,
        retired: usize,
        mounted: usize,
    }
    impl HostDispatcher for Host {
        fn prepare_owner(
            &mut self,
            _: OwnerHandle,
            _: OwnerKind,
            _: Option<OwnerHandle>,
        ) -> Result<(), String> {
            self.prepared += 1;
            Err("prepare rejected".into())
        }
        fn mount_owner(&mut self, _: OwnerHandle) -> Result<(), String> {
            self.mounted += 1;
            Ok(())
        }
        fn retire_owner(&mut self, _: OwnerHandle) {
            self.retired += 1;
        }
    }
    let mut ids = SequenceIdGenerator::new(72_200_000);
    let (program, _, _, _) = counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Scene, None).unwrap();
    let child = session.create_owner(OwnerKind::Ui, Some(owner)).unwrap();
    let mut host = Host::default();
    let instance = session
        .register_instance(child, program, Default::default(), &host)
        .unwrap();
    let object = session
        .register_object(child, ObjectKind::UiWidget)
        .unwrap();
    assert!(session.prepare_owner(owner, &mut host).is_err());
    assert_eq!(session.observe().owners, 0);
    assert_eq!(session.observe().instances, 0);
    assert!(
        session
            .validate_handle(RuntimeHandle::Instance(instance))
            .is_err()
    );
    assert!(
        session
            .validate_handle(RuntimeHandle::Object(object))
            .is_err()
    );
    assert!(session.mount_owner(owner, &mut host).is_err());
    assert_eq!((host.prepared, host.mounted, host.retired), (1, 0, 2));
}

#[test]
fn failed_mount_retires_all_prepared_children_bindings_and_instances() {
    struct FailMount {
        retired: usize,
    }
    impl HostDispatcher for FailMount {
        fn mount_owner(&mut self, _: OwnerHandle) -> Result<(), String> {
            Err("mount rejected".into())
        }
        fn retire_owner(&mut self, _: OwnerHandle) {
            self.retired += 1;
        }
    }
    let mut ids = SequenceIdGenerator::new(71_900_000);
    let (p, _, _, _) = counter(&mut ids);
    let mut s = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = FailMount { retired: 0 };
    let owner = s.create_owner(OwnerKind::Scene, None).unwrap();
    let child = s.create_owner(OwnerKind::Ui, Some(owner)).unwrap();
    let instance = s
        .register_instance(owner, p, Default::default(), &host)
        .unwrap();
    s.register_object(child, ObjectKind::UiWidget).unwrap();
    assert!(s.mount_owner(owner, &mut host).is_err());
    assert_eq!(s.observe().owners, 0);
    assert_eq!(s.observe().instances, 0);
    assert!(
        s.validate_handle(RuntimeHandle::Instance(instance))
            .is_err()
    );
    assert_eq!(host.retired, 2);
}

#[test]
fn nullable_handle_default_preserves_none_and_accepts_only_a_live_override() {
    let mut ids = SequenceIdGenerator::new(72_300_000);
    let mut program = CompiledProgram::new(owner(&mut ids));
    let variable = ids.generate();
    program
        .variables
        .insert(variable, (ValueType::Handle, Value::None));
    let program = Arc::new(program);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let handle = session
        .register_object(owner, ObjectKind::UiWidget)
        .unwrap();
    let mut host = NullHost;
    let empty = session
        .register_instance(owner, program.clone(), Default::default(), &host)
        .unwrap();
    assert_eq!(session.variable(empty, variable).unwrap(), Value::None);
    assert_eq!(
        session.objects.len(),
        1,
        "null registration must not invent a live object"
    );
    let value = Value::Handle(RuntimeHandle::Object(handle));
    let live = session
        .register_instance(
            owner,
            program.clone(),
            BTreeMap::from([(variable, value.clone())]),
            &host,
        )
        .unwrap();
    assert_eq!(session.variable(live, variable).unwrap(), value);
    assert_eq!(session.variable(empty, variable).unwrap(), Value::None);
    session.set_variable(live, variable, Value::None).unwrap();
    assert_eq!(session.variable(live, variable).unwrap(), Value::None);
    session.set_variable(live, variable, value.clone()).unwrap();
    let instance_count = session.observe().instances;
    assert!(
        session
            .register_instance(
                owner,
                program.clone(),
                BTreeMap::from([(variable, Value::Object("not-a-handle".into()))]),
                &host
            )
            .is_err()
    );
    assert_eq!(session.observe().instances, instance_count);
    session.destroy_owner(owner, &mut host).unwrap();
    assert!(session.variable(live, variable).is_err());
    let replacement = session.create_owner(OwnerKind::Ui, None).unwrap();
    assert!(
        session
            .register_instance(
                replacement,
                program,
                BTreeMap::from([(variable, value)]),
                &host
            )
            .is_err()
    );
    assert_eq!(session.observe().instances, 0);
}

#[test]
fn nullable_resource_default_accepts_only_an_exact_frozen_resource_override() {
    let mut ids = SequenceIdGenerator::new(72_400_000);
    let source = owner(&mut ids);
    let resource = FrozenResourceRef {
        project: source.project,
        resource: ids.generate::<OwnerId>().into_raw(),
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    let mut unknown = resource;
    unknown.version = ResourceVersion::Published {
        revision: ids.generate::<OwnerId>().into_raw(),
    };
    let mut program = CompiledProgram::new(source);
    let variable = ids.generate();
    program
        .variables
        .insert(variable, (ValueType::Resource, Value::None));
    let program = Arc::new(program);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![resource]).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let host = NullHost;
    let empty = session
        .register_instance(owner, program.clone(), Default::default(), &host)
        .unwrap();
    assert_eq!(session.variable(empty, variable).unwrap(), Value::None);
    assert_eq!(
        session.resources.len(),
        1,
        "nullable default must not synthesize a frozen revision"
    );
    let live = session
        .register_instance(
            owner,
            program.clone(),
            BTreeMap::from([(variable, Value::Resource(resource))]),
            &host,
        )
        .unwrap();
    assert_eq!(
        session.variable(live, variable).unwrap(),
        Value::Resource(resource)
    );
    assert_eq!(session.variable(empty, variable).unwrap(), Value::None);
    let instance_count = session.observe().instances;
    assert!(
        session
            .register_instance(
                owner,
                program.clone(),
                BTreeMap::from([(variable, Value::Resource(unknown))]),
                &host
            )
            .is_err()
    );
    assert_eq!(session.observe().instances, instance_count);
    assert!(
        session
            .set_variable(live, variable, Value::Resource(unknown))
            .is_err()
    );
    assert_eq!(
        session.variable(live, variable).unwrap(),
        Value::Resource(resource)
    );
    session.set_variable(live, variable, Value::None).unwrap();
    assert_eq!(session.variable(live, variable).unwrap(), Value::None);
    assert!(
        session
            .register_instance(
                owner,
                program,
                BTreeMap::from([(variable, Value::Object("not-a-resource".into()))]),
                &host
            )
            .is_err()
    );
    assert_eq!(session.resources.len(), 1);
}

#[test]
fn nullable_variables_do_not_allow_null_host_targets_or_resources_to_dispatch() {
    #[derive(Default)]
    struct Probe {
        calls: usize,
    }
    impl HostDispatcher for Probe {
        fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
            builtin_operation_specs()
                .into_iter()
                .find(|s| s.operation == operation)
        }
        fn command(
            &mut self,
            _: &InvocationScope,
            _: &EffectCallId,
            _: HostOperation,
            _: HostValues,
        ) -> Result<HostValues, String> {
            self.calls += 1;
            Ok(Default::default())
        }
        fn begin_task(
            &mut self,
            _: &InvocationScope,
            _: &EffectCallId,
            _: HostOperation,
            _: HostValues,
        ) -> Result<HostTaskHandle, String> {
            self.calls += 1;
            Err("null resource reached Host".into())
        }
    }
    let mut ids = SequenceIdGenerator::new(72_500_000);
    let program = Arc::new(CompiledProgram::new(owner(&mut ids)));
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let mut probe = Probe::default();
    let instance = session
        .register_instance(owner, program, Default::default(), &probe)
        .unwrap();
    let scope = InvocationScope {
        run: session.run_id(),
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    };
    let call = EffectCallId {
        invocation: scope.invocation,
        frame: ids.generate(),
        node: "null-reference".into(),
        ordinal: 1,
    };
    let mut host = crate::bridge::RuntimeHost {
        session: &mut session,
        dispatcher: &mut probe,
    };
    assert!(
        Host::command(
            &mut host,
            &scope,
            &call,
            HostOperation::UiClose,
            BTreeMap::from([("instance".into(), Value::None)])
        )
        .is_err()
    );
    assert!(
        Host::begin_task(
            &mut host,
            &scope,
            &call,
            HostOperation::UiCreate,
            BTreeMap::from([("resource".into(), Value::None)])
        )
        .is_err()
    );
    assert_eq!(probe.calls, 0);
}

#[test]
fn host_route_targets_exact_handler_even_with_shared_entry_and_event_and_broadcast_waiters() {
    let mut ids = SequenceIdGenerator::new(73_000_000);
    let (program, var, event, wait) = wait_counter(&mut ids);
    let mut program = (*program).clone();
    let a = ids.generate();
    let b = ids.generate();
    let source_a = LocalSource {
        owner: program.owner,
        kind: ObjectKind::UiWidget,
        object: ids.generate::<OwnerId>().into_raw(),
    };
    let source_b = LocalSource {
        object: ids.generate::<OwnerId>().into_raw(),
        ..source_a
    };
    program.bindings.insert(a, CompiledBinding::Local(source_a));
    program.bindings.insert(b, CompiledBinding::Local(source_b));
    program.handlers[0].host_event = "ui.activate".into();
    program.handlers[0].target = Some(a);
    let mut second = program.handlers[0].clone();
    second.target = Some(b);
    second.order = 1;
    program.handlers.push(second);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let handle_a = session.register_local_object(owner, source_a).unwrap();
    let handle_b = session.register_local_object(owner, source_b).unwrap();
    let instance = session
        .register_instance_with_bindings(
            owner,
            Arc::new(program),
            Default::default(),
            BTreeMap::from([
                (a, Value::Handle(RuntimeHandle::Object(handle_a))),
                (b, Value::Handle(RuntimeHandle::Object(handle_b))),
            ]),
            &host,
        )
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    session.start(instance, wait, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe_instance(instance).unwrap().waiting, 1);
    assert_eq!(
        session
            .host_event_routes(instance, "ui.activate", Some(source_a))
            .unwrap()
            .len(),
        1
    );
    let sequences = session
        .emit_host_event(instance, "ui.activate", Some(source_a), Default::default())
        .unwrap();
    assert_eq!(sequences.len(), 1);
    drain(&mut session, &mut host);
    assert_eq!(
        session.variable(instance, var).unwrap(),
        Value::Int(2),
        "only A handler and the Event waiter run"
    );
    session.emit(instance, event, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(
        session.variable(instance, var).unwrap(),
        Value::Int(4),
        "ordinary Event emit still broadcasts to A and B"
    );
    let epoch = session.instances[&instance.instance].state_epoch;
    let value = session.variable(instance, var).unwrap();
    session.invalidate_host_state(instance).unwrap();
    assert_eq!(session.instances[&instance.instance].state_epoch, epoch + 1);
    assert_eq!(session.variable(instance, var).unwrap(), value);
    let mut foreign = source_a;
    foreign.owner.definition = ids.generate();
    assert!(
        session
            .host_event_routes(instance, "ui.activate", Some(foreign))
            .is_err()
    );
    session.destroy_owner(owner, &mut host).unwrap();
    assert!(session.observe_instance(instance).is_err());
    assert!(
        session
            .emit_host_event(instance, "ui.activate", Some(source_a), Default::default())
            .is_err()
    );
}

#[test]
fn host_multi_event_group_reserves_acceptance_and_complete_fanout_without_partial_delivery() {
    let mut ids = SequenceIdGenerator::new(73_100_000);
    let (program, var, event, _) = counter(&mut ids);
    let mut program = (*program).clone();
    program.handlers[0].host_event = "ui.mount".into();
    let second_event = ids.generate();
    program.event_schemas.insert(second_event, vec![]);
    let mut second = program.handlers[0].clone();
    second.event = second_event;
    second.order = 1;
    program.handlers.push(second);
    let limits = RunLimits {
        tasks: 1,
        ..Default::default()
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let mut host = NullHost;
    let instance = instance(
        &mut session,
        &mut host,
        OwnerKind::Ui,
        Arc::new(program.clone()),
    );
    let seq = session
        .emit_host_event(instance, "ui.mount", None, Default::default())
        .unwrap();
    assert_eq!(seq.len(), 2);
    assert!(seq[0] < seq[1]);
    let report = session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(report.faults, 1);
    assert_eq!(
        session.instances[&instance.instance].variables[&var],
        Value::Int(0)
    );
    assert_eq!(session.observe().tasks, 0);
    assert_eq!(session.observe().queued_events, 0);
    let limits = RunLimits {
        events_per_tick: 1,
        ..Default::default()
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let instance = self::instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(program));
    let before = session.events.last_sequence;
    assert!(
        session
            .emit_host_event(instance, "ui.mount", None, Default::default())
            .is_err()
    );
    assert_eq!(session.events.last_sequence, before);
    assert_eq!(session.observe().queued_events, 0);
    session.emit(instance, event, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(session.variable(instance, var).unwrap(), Value::Int(1));
}

#[test]
fn host_group_payloads_use_stable_ports_and_defer_as_a_whole_at_the_frame_boundary() {
    let mut ids = SequenceIdGenerator::new(73_200_000);
    let mut program = CompiledProgram::new(owner(&mut ids));
    let mut ports = Vec::new();
    let mut events = Vec::new();
    let mut variables = Vec::new();
    for order in 0..2 {
        let port = ids.generate();
        let event = ids.generate();
        let variable = ids.generate();
        let parameters = vec![EntryPort {
            id: port,
            name: "value".into(),
            ty: ValueType::Int,
        }];
        program
            .variables
            .insert(variable, (ValueType::Int, Value::Int(0)));
        program.event_schemas.insert(event, parameters.clone());
        let mut graph = Graph::new();
        graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        graph.add_node(Node::new(
            "input",
            NodeKind::Input {
                name: port.to_string(),
                ty: ValueType::Int,
            },
        ));
        graph.add_node(Node::new(
            "set",
            NodeKind::SetVariable {
                variable,
                ty: ValueType::Int,
            },
        ));
        graph.connect("input", "out", "set", "value").unwrap();
        graph.connect_execution("begin", "then", "set").unwrap();
        let key = entry(&mut ids, &mut program, graph, "begin");
        program.entries.get_mut(&key).unwrap().inputs = parameters;
        program.handlers.push(CompiledHandler {
            event,
            entry: key,
            order,
            host_event: "ui.value_changed".into(),
            target: None,
        });
        ports.push(port);
        events.push(event);
        variables.push(variable);
    }
    let limits = RunLimits {
        events_per_tick: 2,
        ..Default::default()
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let mut host = NullHost;
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(program));
    session
        .emit(
            instance,
            events[0],
            BTreeMap::from([(ports[0], Value::Int(5))]),
        )
        .unwrap();
    let accepted = session
        .emit_host_event(
            instance,
            "ui.value_changed",
            None,
            BTreeMap::from([(ports[0], Value::Int(1)), (ports[1], Value::Int(2))]),
        )
        .unwrap();
    assert_eq!(accepted.len(), 2);
    assert_eq!(
        session
            .tick(Duration::ZERO, &mut host)
            .unwrap()
            .dispatched_events,
        1
    );
    assert_eq!(
        session.variable(instance, variables[0]).unwrap(),
        Value::Int(5)
    );
    assert_eq!(
        session.variable(instance, variables[1]).unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        session
            .tick(Duration::ZERO, &mut host)
            .unwrap()
            .dispatched_events,
        2
    );
    assert_eq!(
        session.variable(instance, variables[0]).unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        session.variable(instance, variables[1]).unwrap(),
        Value::Int(2)
    );
    let sequence = session.events.last_sequence;
    let extra = ids.generate();
    assert!(
        session
            .emit_host_event(
                instance,
                "ui.value_changed",
                None,
                BTreeMap::from([
                    (ports[0], Value::Int(1)),
                    (ports[1], Value::Int(2)),
                    (extra, Value::Int(3))
                ])
            )
            .is_err()
    );
    assert_eq!(session.events.last_sequence, sequence);
}

#[test]
fn mounting_a_candidate_while_paused_never_resumes_the_run_or_calls_the_host() {
    #[derive(Default)]
    struct Probe {
        mounts: usize,
    }
    impl HostDispatcher for Probe {
        fn mount_owner(&mut self, _: OwnerHandle) -> Result<(), String> {
            self.mounts += 1;
            Ok(())
        }
    }
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = Probe::default();
    let first = session.create_owner(OwnerKind::Ui, None).unwrap();
    session.mount_owner(first, &mut host).unwrap();
    session.pause().unwrap();
    let candidate = session.create_owner(OwnerKind::Ui, None).unwrap();
    assert!(session.mount_owner(candidate, &mut host).is_err());
    assert_eq!(host.mounts, 1);
    assert_eq!(session.observe().state, RunState::Paused);
    session.resume().unwrap();
    session.mount_owner(candidate, &mut host).unwrap();
    assert_eq!(host.mounts, 2);
}

#[test]
fn lifecycle_safe_point_preserves_sync_continuation_and_close_cancels_it_before_old_scope_access() {
    let mut ids = SequenceIdGenerator::new(73_300_000);
    let (program, var, key) = boundary_program(&mut ids);
    let mut host = BoundaryHost::default();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    session.start(instance, key, Default::default()).unwrap();
    let first = session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(first.yielded, 1);
    assert_eq!(host.calls, 1);
    assert_eq!(session.variable(instance, var).unwrap(), Value::Int(0));
    assert_eq!(
        session.tick(Duration::ZERO, &mut host).unwrap().steps,
        0,
        "pending lifecycle work stops the entire tick"
    );
    host.pending = false;
    drain(&mut session, &mut host);
    assert_eq!(session.variable(instance, var).unwrap(), Value::Int(1));
    assert_eq!(host.calls, 1, "continuation cannot repeat the Host command");
    let instance2 = self::instance(&mut session, &mut host, OwnerKind::Ui, program);
    session.start(instance2, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert!(host.pending);
    session.close_owner(instance2.owner, &mut host).unwrap();
    host.pending = false;
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert!(session.variable(instance2, var).is_err());
    assert_eq!(host.calls, 2);
}

#[derive(Default)]
struct BoundaryHost {
    pending: bool,
    calls: usize,
    retired: usize,
}
impl HostDispatcher for BoundaryHost {
    fn safe_point_required(&self) -> bool {
        self.pending
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        builtin_operation_specs()
            .into_iter()
            .find(|spec| spec.operation == operation)
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        self.calls += 1;
        self.pending = true;
        Ok(Default::default())
    }
    fn retire_owner(&mut self, _: OwnerHandle) {
        self.retired += 1;
    }
}
fn boundary_program(ids: &mut SequenceIdGenerator) -> (Arc<CompiledProgram>, VariableId, EntryKey) {
    let mut program = CompiledProgram::new(owner(ids));
    let variable = ids.generate();
    program
        .variables
        .insert(variable, (ValueType::Int, Value::Int(0)));
    program.required_specs.push(
        builtin_operation_specs()
            .into_iter()
            .find(|spec| spec.operation == HostOperation::RuntimeLog)
            .unwrap(),
    );
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    graph.add_node(Node::new(
        "log",
        NodeKind::HostCommand {
            operation: HostOperation::RuntimeLog,
            inputs: BTreeMap::from([("value".into(), ValueType::Any)]),
            outputs: Default::default(),
        },
    ));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    graph.connect("one", "out", "log", "value").unwrap();
    graph.connect("one", "out", "set", "value").unwrap();
    graph.connect_execution("begin", "then", "log").unwrap();
    graph.connect_execution("log", "then", "set").unwrap();
    let key = entry(ids, &mut program, graph, "begin");
    (Arc::new(program), variable, key)
}

#[test]
fn paused_close_runs_unmount_once_ignores_business_safe_point_and_retires_all_inputs() {
    let mut ids = SequenceIdGenerator::new(73_400_000);
    let (program, _, key) = boundary_program(&mut ids);
    let mut program = (*program).clone();
    let event = ids.generate();
    program.event_schemas.insert(event, vec![]);
    program.handlers.push(CompiledHandler {
        event,
        entry: key,
        order: 0,
        host_event: "ui.unmount".into(),
        target: None,
    });
    let mut host = BoundaryHost::default();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(program));
    session.pause().unwrap();
    host.pending = true;
    let report = session.close_owner(instance.owner, &mut host).unwrap();
    assert_eq!(report.handlers, 1);
    assert_eq!(report.faults, 0);
    assert_eq!(host.calls, 1);
    assert_eq!(host.retired, 1);
    assert_eq!(session.observe().instances, 0);
    assert_eq!(session.observe().waiting, 0);
    assert!(
        session
            .close_owner(instance.owner, &mut host)
            .unwrap()
            .already_closed
    );
    assert_eq!(host.calls, 1);
    assert_eq!(host.retired, 1);
    assert!(session.emit(instance, event, Default::default()).is_err());
}

#[test]
fn unmount_forbids_delay_and_always_retires_and_never_mounted_candidates_remain_silent() {
    let mut ids = SequenceIdGenerator::new(73_500_000);
    let (program, _, key) = delay_program(&mut ids);
    let mut program = (*program).clone();
    let event = ids.generate();
    program.event_schemas.insert(event, vec![]);
    program.handlers.push(CompiledHandler {
        event,
        entry: key,
        order: 0,
        host_event: "ui.unmount".into(),
        target: None,
    });
    let mut host = BoundaryHost::default();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let instance = instance(
        &mut session,
        &mut host,
        OwnerKind::Ui,
        Arc::new(program.clone()),
    );
    session.start(instance, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().waiting, 1);
    let report = session.close_owner(instance.owner, &mut host).unwrap();
    assert_eq!(report.handlers, 1);
    assert_eq!(report.faults, 1);
    assert_eq!(session.observe().owners, 0);
    assert_eq!(session.observe().waiting, 0);
    assert_eq!(session.observe().tasks, 0);
    assert_eq!(host.retired, 1);
    let candidate = session.create_owner(OwnerKind::Ui, None).unwrap();
    session
        .register_instance(candidate, Arc::new(program), Default::default(), &host)
        .unwrap();
    assert_eq!(
        session.close_owner(candidate, &mut host).unwrap().handlers,
        0
    );
    assert_eq!(host.retired, 2);
}

#[test]
fn synchronous_close_step_budget_is_shared_and_failure_still_retires() {
    let mut ids = SequenceIdGenerator::new(73_600_000);
    let (program, _, key) = boundary_program(&mut ids);
    let mut program = (*program).clone();
    let event = ids.generate();
    program.event_schemas.insert(event, vec![]);
    program.handlers.push(CompiledHandler {
        event,
        entry: key,
        order: 0,
        host_event: "ui.unmount".into(),
        target: None,
    });
    let limits = RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let mut host = BoundaryHost::default();
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(program));
    let report = session.close_owner(handle.owner, &mut host).unwrap();
    assert_eq!(report.faults, 1);
    assert!(report.steps <= 1);
    assert_eq!(host.calls, 0);
    assert_eq!(host.retired, 1);
    assert_eq!(session.observe().owners, 0);
    assert_eq!(session.observe().instances, 0);
}

#[test]
fn public_property_exact_source_signature_and_parent_only_preparing_setter() {
    let mut ids = SequenceIdGenerator::new(74_000_000);
    let target_source = owner(&mut ids);
    let variable = ids.generate();
    let export = ids.generate();
    let import = ids.generate();
    let input = ids.generate();
    let output = ids.generate();
    let mut signature = PublicInterfaceSignature {
        declaration_source: None,
        required_types: Default::default(),
        required_import_types: Default::default(),
        required_library_types: vec![],
        qualified: QualifiedInterface {
            project: target_source.project,
            owner_asset: target_source.resource,
            definition: target_source.definition,
            export,
        },
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: input,
            name: "value".into(),
            data_type: PinType::Integer,
        }],
        outputs: vec![PortDeclaration {
            id: output,
            name: "value".into(),
            data_type: PinType::Integer,
        }],
    };
    let resource = FrozenResourceRef {
        project: target_source.project,
        resource: target_source.resource,
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    signature.declaration_source = Some(blueprint_definition::DeclarationSource {
        project: resource.project,
        asset: resource.resource,
        definition: target_source.definition,
        pinned_revision: match resource.version {
            ResourceVersion::Published { revision } => Some(revision),
            _ => None,
        },
    });
    let mut target_program = CompiledProgram::new(target_source);
    target_program
        .variables
        .insert(variable, (ValueType::Int, Value::Int(0)));
    target_program.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Property { variable },
        },
    );
    target_program.definition_source = Some(DefinitionSourceKey {
        resource,
        definition: target_source.definition,
    });
    let mut caller_program = CompiledProgram::new(owner(&mut ids));
    caller_program.imports.insert(
        import,
        CompiledInterfaceImport {
            resource,
            signature: signature.clone(),
        },
    );
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    session.freeze_resources(vec![resource]).unwrap();
    let caller = instance(
        &mut session,
        &mut host,
        OwnerKind::Scene,
        Arc::new(caller_program),
    );
    let candidate = session
        .create_owner(OwnerKind::Ui, Some(caller.owner))
        .unwrap();
    let target = session
        .register_instance(
            candidate,
            Arc::new(target_program.clone()),
            Default::default(),
            &host,
        )
        .unwrap();
    session.attach_source_resource(target, resource).unwrap();
    assert!(
        session
            .resolve_public_endpoint(caller, import, RuntimeHandle::Owner(candidate))
            .is_err()
    );
    let lease = session
        .resolve_public_setter(caller, import, RuntimeHandle::Owner(candidate))
        .unwrap();
    assert!(session.get_public_property(&lease).is_err());
    let caller_scope = InvocationScope {
        run: session.run_id(),
        owner: caller.owner,
        instance: caller,
        invocation: ids.generate(),
        task: ids.generate(),
    };
    let ticket = session
        .begin_public_request(
            caller_scope,
            lease,
            BTreeMap::from([(input, Value::Int(7))]),
        )
        .unwrap();
    // Preparing setter is a direct atomic initialization, with a bounded caller receipt.
    assert!(session.public.requests.is_empty());
    assert_eq!(session.variable(target, variable).unwrap(), Value::Int(7));
    let _ = ticket;
    session.mount_owner(candidate, &mut host).unwrap();
    let lease = session
        .resolve_public_endpoint(caller, import, RuntimeHandle::Instance(target))
        .unwrap();
    assert_eq!(session.get_public_property(&lease).unwrap(), Value::Int(7));
    let mut incomplete = (*session.instances[&caller.instance].program).clone();
    incomplete
        .imports
        .get_mut(&import)
        .unwrap()
        .signature
        .declaration_source = None;
    let incomplete_caller = self::instance(
        &mut session,
        &mut host,
        OwnerKind::Scene,
        Arc::new(incomplete),
    );
    assert!(
        session
            .resolve_public_endpoint(incomplete_caller, import, RuntimeHandle::Instance(target))
            .is_err(),
        "an import missing declaration identity cannot match the complete endpoint"
    );
    let mut stale_resource = resource;
    stale_resource.version = ResourceVersion::Published {
        revision: ids.generate::<OwnerId>().into_raw(),
    };
    assert!(session.validate_resource(stale_resource).is_err());
    let outsider_program = session.instances[&caller.instance].program.clone();
    let outsider = self::instance(&mut session, &mut host, OwnerKind::Scene, outsider_program);
    let other = session
        .create_owner(OwnerKind::Ui, Some(caller.owner))
        .unwrap();
    let child = session
        .register_instance(other, Arc::new(target_program), Default::default(), &host)
        .unwrap();
    session.attach_source_resource(child, resource).unwrap();
    assert!(
        session
            .resolve_public_setter(outsider, import, RuntimeHandle::Owner(other))
            .is_err()
    );
    session.close_owner(candidate, &mut host).unwrap();
    assert!(session.get_public_property(&lease).is_err());
}

#[test]
fn vm_public_setter_waits_for_target_fifo_and_resumes_before_mount_without_deadlock() {
    let mut ids = SequenceIdGenerator::new(74_100_000);
    let target_source = owner(&mut ids);
    let export = ids.generate();
    let import = ids.generate();
    let input = ids.generate();
    let output = ids.generate();
    let variable = ids.generate();
    let signature = PublicInterfaceSignature {
        declaration_source: None,
        required_types: Default::default(),
        required_import_types: Default::default(),
        required_library_types: vec![],
        qualified: QualifiedInterface {
            project: target_source.project,
            owner_asset: target_source.resource,
            definition: target_source.definition,
            export,
        },
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: input,
            name: "value".into(),
            data_type: PinType::Integer,
        }],
        outputs: vec![PortDeclaration {
            id: output,
            name: "value".into(),
            data_type: PinType::Integer,
        }],
    };
    let resource = FrozenResourceRef {
        project: target_source.project,
        resource: target_source.resource,
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![resource]).unwrap();
    let mut host = NullHost;
    let caller_owner = session.create_owner(OwnerKind::Scene, None).unwrap();
    let child = session
        .create_owner(OwnerKind::Ui, Some(caller_owner))
        .unwrap();
    let mut target = CompiledProgram::new(target_source);
    target
        .variables
        .insert(variable, (ValueType::Int, Value::Int(0)));
    target.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Property { variable },
        },
    );
    let target = session
        .register_instance(child, Arc::new(target), Default::default(), &host)
        .unwrap();
    session.attach_source_resource(target, resource).unwrap();
    let mut caller = CompiledProgram::new(owner(&mut ids));
    let finished = ids.generate();
    caller
        .variables
        .insert(finished, (ValueType::Bool, Value::Bool(false)));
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
            value: Value::Handle(RuntimeHandle::Owner(child)),
        },
    ));
    graph.add_node(Node::new(
        "value",
        NodeKind::Const {
            value: Value::Int(17),
        },
    ));
    graph.add_node(Node::new(
        "call",
        NodeKind::PublicCall {
            import,
            inputs: BTreeMap::from([
                ("target".into(), ValueType::Handle),
                (input.to_string(), ValueType::Int),
            ]),
            outputs: BTreeMap::new(),
        },
    ));
    graph.add_node(Node::new(
        "done",
        NodeKind::Const {
            value: Value::Bool(true),
        },
    ));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable: finished,
            ty: ValueType::Bool,
        },
    ));
    graph.connect("target", "out", "call", "target").unwrap();
    graph
        .connect("value", "out", "call", &input.to_string())
        .unwrap();
    graph.connect("done", "out", "set", "value").unwrap();
    graph.connect_execution("begin", "then", "call").unwrap();
    graph.connect_execution("call", "completed", "set").unwrap();
    let main = entry(&mut ids, &mut caller, graph, "begin");
    let caller = session
        .register_instance(caller_owner, Arc::new(caller), Default::default(), &host)
        .unwrap();
    session.mount_owner(caller_owner, &mut host).unwrap();
    session.start(caller, main, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(session.variable(target, variable).unwrap(), Value::Int(17));
    assert_eq!(
        session.variable(caller, finished).unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        session.owners.records[&child.owner].state,
        OwnerState::Preparing
    );
    assert_eq!(session.observe().waiting, 0);
}

#[test]
fn ui_create_public_initialization_then_mount_runs_ready_after_the_injected_value() {
    #[derive(Default)]
    struct Host {
        create: Option<HostTaskHandle>,
        mount: Option<OwnerHandle>,
        mounted: usize,
    }
    impl HostDispatcher for Host {
        fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
            builtin_operation_specs()
                .into_iter()
                .find(|spec| spec.operation == operation)
        }
        fn safe_point_required(&self) -> bool {
            self.mount.is_some()
        }
        fn begin_task(
            &mut self,
            scope: &InvocationScope,
            _: &EffectCallId,
            _: HostOperation,
            _: HostValues,
        ) -> Result<HostTaskHandle, String> {
            let ticket = HostTaskHandle {
                instance: scope.instance,
                task: cell_id::SystemIdGenerator.generate(),
                generation: 1,
            };
            self.create = Some(ticket);
            Ok(ticket)
        }
        fn command(
            &mut self,
            _: &InvocationScope,
            _: &EffectCallId,
            _: HostOperation,
            values: HostValues,
        ) -> Result<HostValues, String> {
            if let Some(Value::Handle(RuntimeHandle::Owner(owner))) = values.get("instance") {
                self.mount = Some(*owner);
                Ok(Default::default())
            } else {
                Err("invalid UI instance".into())
            }
        }
        fn mount_owner(&mut self, _: OwnerHandle) -> Result<(), String> {
            self.mounted += 1;
            Ok(())
        }
    }
    let mut ids = SequenceIdGenerator::new(74_200_000);
    let ui_source = owner(&mut ids);
    let export = ids.generate();
    let import = ids.generate();
    let input = ids.generate();
    let output = ids.generate();
    let target_variable = ids.generate();
    let signature = PublicInterfaceSignature {
        declaration_source: None,
        required_types: Default::default(),
        required_import_types: Default::default(),
        required_library_types: vec![],
        qualified: QualifiedInterface {
            project: ui_source.project,
            owner_asset: ui_source.resource,
            definition: ui_source.definition,
            export,
        },
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: input,
            name: "engine".into(),
            data_type: PinType::Handle,
        }],
        outputs: vec![PortDeclaration {
            id: output,
            name: "engine".into(),
            data_type: PinType::Handle,
        }],
    };
    let resource = FrozenResourceRef {
        project: ui_source.project,
        resource: ui_source.resource,
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![resource]).unwrap();
    let caller_owner = session.create_owner(OwnerKind::Scene, None).unwrap();
    let mut caller_program = CompiledProgram::new(owner(&mut ids));
    caller_program.imports.insert(
        import,
        CompiledInterfaceImport {
            resource,
            signature: signature.clone(),
        },
    );
    caller_program.required_specs = builtin_operation_specs()
        .into_iter()
        .filter(|spec| {
            matches!(
                spec.operation,
                HostOperation::UiCreate | HostOperation::UiMount
            )
        })
        .collect();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "resource",
        NodeKind::Const {
            value: Value::Resource(resource),
        },
    ));
    graph.add_node(Node::new(
        "create",
        NodeKind::HostTask {
            operation: HostOperation::UiCreate,
            inputs: BTreeMap::from([("resource".into(), ValueType::Resource)]),
            outputs: BTreeMap::from([("instance".into(), ValueType::Handle)]),
        },
    ));
    graph.add_node(Node::new("engine", NodeKind::OwnerValue));
    graph.add_node(Node::new(
        "inject",
        NodeKind::PublicCall {
            import,
            inputs: BTreeMap::from([
                ("target".into(), ValueType::Handle),
                (input.to_string(), ValueType::Handle),
            ]),
            outputs: Default::default(),
        },
    ));
    graph.add_node(Node::new(
        "region",
        NodeKind::Const {
            value: Value::Name("main".into()),
        },
    ));
    graph.add_node(Node::new(
        "mount",
        NodeKind::HostCommand {
            operation: HostOperation::UiMount,
            inputs: BTreeMap::from([
                ("instance".into(), ValueType::Handle),
                ("region".into(), ValueType::Name),
            ]),
            outputs: Default::default(),
        },
    ));
    for (from, from_port, to, to_port) in [
        ("resource", "out", "create", "resource"),
        ("create", "instance", "inject", "target"),
        ("engine", "out", "inject", &input.to_string()),
        ("create", "instance", "mount", "instance"),
        ("region", "out", "mount", "region"),
    ] {
        graph.connect(from, from_port, to, to_port).unwrap();
    }
    graph.connect_execution("begin", "then", "create").unwrap();
    graph
        .connect_execution("create", "completed", "inject")
        .unwrap();
    graph
        .connect_execution("inject", "completed", "mount")
        .unwrap();
    let entry = entry(&mut ids, &mut caller_program, graph, "begin");
    let mut host = Host::default();
    let caller = session
        .register_instance(
            caller_owner,
            Arc::new(caller_program),
            Default::default(),
            &host,
        )
        .unwrap();
    session.mount_owner(caller_owner, &mut host).unwrap();
    session.start(caller, entry, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.create.take().unwrap();
    // UiCreate installation occurs outside the VM borrow and remains Preparing.
    let child = session
        .create_owner(OwnerKind::Ui, Some(caller_owner))
        .unwrap();
    session.prepare_owner(child, &mut host).unwrap();
    let mut ui = CompiledProgram::new(ui_source);
    ui.variables
        .insert(target_variable, (ValueType::Handle, Value::None));
    ui.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature,
            implementation: CompiledPublicImplementation::Property {
                variable: target_variable,
            },
        },
    );
    let ui = session
        .register_instance(child, Arc::new(ui), Default::default(), &host)
        .unwrap();
    session.attach_source_resource(ui, resource).unwrap();
    session
        .complete_host_task(
            ticket,
            Ok(BTreeMap::from([(
                "instance".into(),
                Value::Handle(RuntimeHandle::Owner(child)),
            )])),
        )
        .unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(
        session.variable(ui, target_variable).unwrap(),
        Value::Handle(RuntimeHandle::Owner(caller_owner))
    );
    assert_eq!(
        session.owners.records[&child.owner].state,
        OwnerState::Preparing
    );
    assert_eq!(host.mount, Some(child));
    host.mount = None;
    session.mount_owner(child, &mut host).unwrap();
    assert_eq!(
        session.variable(ui, target_variable).unwrap(),
        Value::Handle(RuntimeHandle::Owner(caller_owner))
    );
    assert_eq!(
        session.owners.records[&child.owner].state,
        OwnerState::Ready
    );
    drain(&mut session, &mut host);
    assert_eq!(session.observe().waiting, 0);
    assert_eq!(session.observe().tasks, 0);
}

#[test]
fn public_signal_uses_exact_source_and_stable_port_mapping_with_fresh_receiver_invocations() {
    let mut ids = SequenceIdGenerator::new(74_300_000);
    let source = owner(&mut ids);
    let export = ids.generate();
    let import = ids.generate();
    let source_event = ids.generate();
    let source_port = ids.generate();
    let export_port = ids.generate();
    let receiver_event = ids.generate();
    let receiver_port = ids.generate();
    let variable = ids.generate();
    let signature = PublicInterfaceSignature {
        declaration_source: None,
        required_types: Default::default(),
        required_import_types: Default::default(),
        required_library_types: vec![],
        qualified: QualifiedInterface {
            project: source.project,
            owner_asset: source.resource,
            definition: source.definition,
            export,
        },
        kind: InterfaceKind::Event,
        inputs: vec![PortDeclaration {
            id: export_port,
            name: "rpm".into(),
            data_type: PinType::Integer,
        }],
        outputs: vec![],
    };
    let resource = FrozenResourceRef {
        project: source.project,
        resource: source.resource,
        kind: ResourceKind::Scene,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    let mut sender = CompiledProgram::new(source);
    sender.event_schemas.insert(
        source_event,
        vec![EntryPort {
            id: source_port,
            name: "rpm".into(),
            ty: ValueType::Int,
        }],
    );
    sender.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Event {
                event: source_event,
                port_map: BTreeMap::from([(export_port, source_port)]),
            },
        },
    );
    let mut receiver = CompiledProgram::new(owner(&mut ids));
    receiver.imports.insert(
        import,
        CompiledInterfaceImport {
            resource,
            signature,
        },
    );
    receiver
        .variables
        .insert(variable, (ValueType::Int, Value::Int(0)));
    let ports = vec![EntryPort {
        id: receiver_port,
        name: "rpm".into(),
        ty: ValueType::Int,
    }];
    receiver.event_schemas.insert(receiver_event, ports.clone());
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: receiver_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    graph.connect("input", "out", "set", "value").unwrap();
    graph.connect_execution("begin", "then", "set").unwrap();
    let entry = entry(&mut ids, &mut receiver, graph, "begin");
    receiver.entries.get_mut(&entry).unwrap().inputs = ports;
    receiver.handlers.push(CompiledHandler {
        event: receiver_event,
        entry,
        order: 0,
        host_event: "local.signal".into(),
        target: None,
    });
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![resource]).unwrap();
    let mut host = NullHost;
    let owner = session.create_owner(OwnerKind::Scene, None).unwrap();
    let sender = session
        .register_instance(owner, Arc::new(sender), Default::default(), &host)
        .unwrap();
    session.attach_source_resource(sender, resource).unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    let receiver = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(receiver));
    let lease = session
        .resolve_public_endpoint(receiver, import, RuntimeHandle::Owner(owner))
        .unwrap();
    session
        .subscribe_public_signal(lease.clone(), receiver_event)
        .unwrap();
    session
        .subscribe_public_signal(lease, receiver_event)
        .unwrap();
    for rpm in [10, 20, 30] {
        session
            .emit(
                sender,
                source_event,
                BTreeMap::from([(source_port, Value::Int(rpm))]),
            )
            .unwrap();
    }
    drain(&mut session, &mut host);
    assert_eq!(
        session.variable(receiver, variable).unwrap(),
        Value::Int(30)
    );
    assert_eq!(
        session.take_completed().len(),
        3,
        "signals create new invocations rather than accumulating WaitEvent loop budgets"
    );
    let epoch = session.query_epoch;
    session.close_owner(owner, &mut host).unwrap();
    assert!(session.query_epoch > epoch);
    assert!(
        session
            .resolve_public_endpoint(receiver, import, RuntimeHandle::Owner(owner))
            .is_err()
    );
    assert_eq!(session.observe().waiting, 0);
}

#[test]
fn host_install_failure_is_exact_invocation_and_preserves_independent_scene_owner() {
    let mut ids = SequenceIdGenerator::new(74_400_000);
    let (program, var, entry) = boundary_program(&mut ids);
    let mut host = BoundaryHost::default();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let caller = instance(&mut session, &mut host, OwnerKind::Scene, program);
    session.start(caller, entry, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let task = session.scheduler.tasks.values().next().unwrap();
    let scope = task.scope;
    let source = task.vm.source_location();
    let mut wrong = scope;
    wrong.invocation = ids.generate();
    assert!(
        session
            .report_host_install_failure(wrong, "late result".into())
            .is_err()
    );
    assert_eq!(session.observe().tasks, 1);
    session
        .report_host_install_failure(scope, "mount candidate exceeds memory budget".into())
        .unwrap();
    assert_eq!(session.observe().owners, 1);
    assert_eq!(session.observe().instances, 1);
    assert_eq!(session.observe().tasks, 0);
    assert_eq!(session.variable(caller, var).unwrap(), Value::Int(0));
    assert_eq!(
        session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .scope
            .as_deref()
            .copied(),
        Some(scope)
    );
    assert_eq!(
        session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .source
            .as_deref(),
        source.as_ref(),
        "the fault keeps the exact VM source alongside its invocation scope",
    );
    assert!(
        session
            .report_host_install_failure(scope, "duplicate".into())
            .is_err()
    );
    host.pending = false;
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.variable(caller, var).unwrap(), Value::Int(0));
    assert_ne!(session.observe().state, RunState::Stopped);
}

#[test]
fn public_function_queued_call_returns_stable_ports_and_selects_exact_historical_source() {
    let mut ids = SequenceIdGenerator::new(74_500_000);
    let source = owner(&mut ids);
    let export = ids.generate();
    let import = ids.generate();
    let input = ids.generate();
    let output = ids.generate();
    let result_variable = ids.generate();
    let signature = PublicInterfaceSignature {
        declaration_source: None,
        required_types: Default::default(),
        required_import_types: Default::default(),
        required_library_types: vec![],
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
    };
    let old = FrozenResourceRef {
        project: source.project,
        resource: source.resource,
        kind: ResourceKind::Blueprint,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    let mut current = old;
    current.version = ResourceVersion::Published {
        revision: ids.generate::<OwnerId>().into_raw(),
    };
    let mut target = CompiledProgram::new(source);
    let graph_id = ids.generate();
    let entry = EntryKey::Function(export);
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: input.to_string(),
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    graph.add_node(Node::new("add", NodeKind::Add));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(output.to_string(), ValueType::Int)]),
        },
    ));
    graph.connect("input", "out", "add", "lhs").unwrap();
    graph.connect("one", "out", "add", "rhs").unwrap();
    graph
        .connect("add", "sum", "return", &output.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "return").unwrap();
    target.graphs.insert(graph_id, Arc::new(graph));
    target.entries.insert(
        entry,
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
    target.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Entry { entry },
        },
    );
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![old, current]).unwrap();
    let mut host = NullHost;
    let owner = session.create_owner(OwnerKind::Application, None).unwrap();
    let old_instance = session
        .register_instance(owner, Arc::new(target.clone()), Default::default(), &host)
        .unwrap();
    session.attach_source_resource(old_instance, old).unwrap();
    let current_instance = session
        .register_instance(owner, Arc::new(target), Default::default(), &host)
        .unwrap();
    session
        .attach_source_resource(current_instance, current)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    let mut caller = CompiledProgram::new(self::owner(&mut ids));
    caller
        .variables
        .insert(result_variable, (ValueType::Int, Value::Int(0)));
    caller.imports.insert(
        import,
        CompiledInterfaceImport {
            resource: old,
            signature,
        },
    );
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "target",
        NodeKind::Const {
            value: Value::Handle(RuntimeHandle::Owner(owner)),
        },
    ));
    graph.add_node(Node::new(
        "value",
        NodeKind::Const {
            value: Value::Int(41),
        },
    ));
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
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable: result_variable,
            ty: ValueType::Int,
        },
    ));
    graph.connect("target", "out", "call", "target").unwrap();
    graph
        .connect("value", "out", "call", &input.to_string())
        .unwrap();
    graph
        .connect("call", &output.to_string(), "set", "value")
        .unwrap();
    graph.connect_execution("begin", "then", "call").unwrap();
    graph.connect_execution("call", "completed", "set").unwrap();
    let main = self::entry(&mut ids, &mut caller, graph, "begin");
    let caller = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(caller));
    assert!(
        session
            .resolve_public_endpoint(caller, import, RuntimeHandle::Instance(current_instance))
            .is_err()
    );
    let lease = session
        .resolve_public_endpoint(caller, import, RuntimeHandle::Owner(owner))
        .unwrap();
    assert_eq!(lease.target_for_test(), old_instance);
    session.start(caller, main, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(
        session.variable(caller, result_variable).unwrap(),
        Value::Int(42)
    );
    assert_eq!(session.observe().waiting, 0);
    assert!(session.public.requests.is_empty());
}

#[test]
fn frozen_resource_manifest_cannot_be_extended_or_substituted_after_preparation() {
    let mut ids = SequenceIdGenerator::new(72_000_000);
    let source = owner(&mut ids);
    let resource = FrozenResourceRef {
        project: source.project,
        resource: ids.generate::<OwnerId>().into_raw(),
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    let mut unknown = resource;
    unknown.version = ResourceVersion::Published {
        revision: ids.generate::<OwnerId>().into_raw(),
    };
    let mut s = RunSession::new(Default::default(), Default::default()).unwrap();
    assert!(s.validate_resource(resource).is_err());
    s.freeze_resources(vec![resource]).unwrap();
    s.validate_resource(resource).unwrap();
    assert!(s.validate_resource(unknown).is_err());
    assert!(s.freeze_resources(vec![unknown]).is_err());
    let mut p = CompiledProgram::new(source);
    let binding = ids.generate();
    p.bindings
        .insert(binding, CompiledBinding::Resource(resource));
    let owner = s.create_owner(OwnerKind::Ui, None).unwrap();
    let host = NullHost;
    let a = s
        .register_instance(owner, Arc::new(p.clone()), Default::default(), &host)
        .unwrap();
    assert!(
        s.register_instance_with_bindings(
            owner,
            Arc::new(p),
            Default::default(),
            BTreeMap::from([(binding, Value::Resource(unknown))]),
            &host
        )
        .is_err()
    );
    assert_eq!(
        s.instances[&a.instance].bindings[&binding],
        Value::Resource(resource)
    );
}

#[derive(Default)]
struct OwnedServiceHost {
    tasks: FakeTasks,
    application: Option<OwnerHandle>,
    dispositions: Vec<(HostTaskHandle, CancelDisposition)>,
}
impl HostDispatcher for OwnedServiceHost {
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.dispositions
            .push((ticket, CancelDisposition::CancelWork));
        self.tasks.cancel_task(scope, ticket);
    }
    fn task_lifetime(&self, _: &InvocationScope, _: HostOperation) -> HostTaskLifetime {
        self.application
            .map(HostTaskLifetime::Application)
            .unwrap_or(HostTaskLifetime::Invocation)
    }
    fn operation_spec(&self, op: HostOperation) -> Option<HostOperationSpec> {
        self.tasks.operation_spec(op)
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        op: HostOperation,
        args: HostValues,
    ) -> Result<HostTaskHandle, String> {
        self.tasks.begin_task(scope, call, op, args)
    }
    fn cancel_task_with_disposition(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        disposition: CancelDisposition,
    ) {
        self.dispositions.push((ticket, disposition));
        if disposition == CancelDisposition::CancelWork {
            self.tasks.cancel_task(scope, ticket);
        }
    }
}
fn owned_service_fixture(
    limits: RunLimits,
) -> (
    RunSession,
    OwnedServiceHost,
    OwnerHandle,
    InstanceHandle,
    VariableId,
    EntryKey,
) {
    let mut ids = SequenceIdGenerator::new(76_000_000);
    let (program, variable, key) = host_task_program(&mut ids);
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let mut host = OwnedServiceHost::default();
    let application = session.create_owner(OwnerKind::Application, None).unwrap();
    session.mount_owner(application, &mut host).unwrap();
    host.application = Some(application);
    let owner = session
        .create_owner(OwnerKind::Ui, Some(application))
        .unwrap();
    let caller = session
        .register_instance(owner, program, Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    (session, host, application, caller, variable, key)
}

#[test]
fn accepted_application_service_survives_origin_close_without_reviving_its_receipt() {
    let (mut session, mut host, application, caller, _, key) =
        owned_service_fixture(Default::default());
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.tasks.tickets[0];
    let before = session.service_wait(ticket).unwrap();
    assert_eq!(before.origin.instance, caller);
    assert_eq!(before.application, application);
    assert!(before.receipt_attached);
    session.close_owner(caller.owner, &mut host).unwrap();
    assert_eq!(session.observe().tasks, 0);
    assert_eq!(session.observe().service_waits, 1);
    assert!(!session.service_wait(ticket).unwrap().receipt_attached);
    assert_eq!(
        host.dispositions,
        vec![(ticket, CancelDisposition::DetachReceipt)]
    );
    // An accepted navigation can install an application-owned candidate after its UI retired.
    let candidate = session
        .create_owner(OwnerKind::Scene, Some(application))
        .unwrap();
    session.mount_owner(candidate, &mut host).unwrap();
    assert_eq!(
        session
            .complete_service_task(
                ticket,
                Ok(BTreeMap::from([("ok".into(), Value::Bool(true))]))
            )
            .unwrap(),
        ServiceCompletion::Detached
    );
    assert_eq!(session.observe().service_waits, 0);
    assert!(session.service_wait(ticket).is_err());
    assert!(
        session
            .complete_service_task(ticket, Ok(Default::default()))
            .is_err()
    );
    assert!(
        session
            .validate_handle(RuntimeHandle::Owner(candidate))
            .is_ok()
    );
}

#[test]
fn paused_service_completion_is_retained_once_and_resumes_only_in_caller_fifo() {
    let (mut session, mut host, _, caller, variable, key) =
        owned_service_fixture(Default::default());
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.tasks.tickets[0];
    session.pause().unwrap();
    assert_eq!(
        session
            .complete_service_task(
                ticket,
                Ok(BTreeMap::from([("ok".into(), Value::Bool(true))]))
            )
            .unwrap(),
        ServiceCompletion::Pending
    );
    assert!(session.service_wait(ticket).unwrap().reply_pending);
    assert!(
        session
            .complete_service_task(ticket, Ok(Default::default()))
            .is_err()
    );
    session.tick(Duration::from_secs(10), &mut host).unwrap();
    assert_eq!(
        session.variable(caller, variable).unwrap(),
        Value::Bool(false)
    );
    assert_eq!(session.observe().service_waits, 1);
    session.resume().unwrap();
    drain(&mut session, &mut host);
    assert_eq!(
        session.variable(caller, variable).unwrap(),
        Value::Bool(true)
    );
    assert_eq!(session.observe().service_waits, 0);
    assert!(session.service_wait(ticket).is_err());
}

#[test]
fn service_result_waits_for_capacity_and_completed_receipt_detach_reclaims_it_immediately() {
    let (mut session, mut host, _, caller, _, key) = owned_service_fixture(Default::default());
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.tasks.tickets[0];
    session.limits.ready_items = 1;
    session.scheduler.enqueue(
        caller.owner.owner,
        crate::scheduler::ReadyWork {
            task: cell_id::SystemIdGenerator.generate(),
            resume: None,
        },
    );
    assert_eq!(
        session
            .complete_service_task(
                ticket,
                Ok(BTreeMap::from([("ok".into(), Value::Bool(true))]))
            )
            .unwrap(),
        ServiceCompletion::Pending
    );
    assert!(session.service_wait(ticket).unwrap().reply_pending);
    session.close_owner(caller.owner, &mut host).unwrap();
    assert_eq!(session.observe().service_waits, 0);
    assert!(session.service_wait(ticket).is_err());
    assert_eq!(
        host.dispositions,
        vec![(ticket, CancelDisposition::DetachReceipt)]
    );
}

#[test]
fn application_stop_cancels_accepted_service_work_once_and_late_result_is_rejected() {
    let (mut session, mut host, application, caller, _, key) =
        owned_service_fixture(Default::default());
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.tasks.tickets[0];
    session.stop(&mut host);
    assert_eq!(session.observe().state, RunState::Stopped);
    assert_eq!(session.observe().service_waits, 0);
    assert_eq!(
        host.dispositions,
        vec![(ticket, CancelDisposition::CancelWork)]
    );
    assert_eq!(host.tasks.cancelled, vec![ticket]);
    session.close_owner(application, &mut host).unwrap();
    assert_eq!(host.tasks.cancelled, vec![ticket]);
    assert!(
        session
            .complete_service_task(ticket, Ok(Default::default()))
            .is_err()
    );
}

#[test]
fn service_task_budget_and_application_identity_are_checked_before_host_effect() {
    let (mut session, mut host, _, caller, _, key) = owned_service_fixture(RunLimits {
        tasks: 1,
        ..Default::default()
    });
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert!(host.tasks.tickets.is_empty());
    assert_eq!(session.observe().service_waits, 0);
    assert!(
        session
            .observe()
            .diagnostics
            .iter()
            .any(|error| error.message.contains("reservation"))
    );

    let (mut session, mut host, _, caller, _, key) = owned_service_fixture(Default::default());
    let unrelated = session.create_owner(OwnerKind::Application, None).unwrap();
    session.mount_owner(unrelated, &mut host).unwrap();
    host.application = Some(unrelated);
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert!(host.tasks.tickets.is_empty());
    assert!(
        session
            .observe()
            .diagnostics
            .iter()
            .any(|error| error.message.contains("ancestry"))
    );
}

#[test]
fn service_wait_keeps_pure_application_alive_after_its_origin_is_detached() {
    let (mut session, mut host, _, caller, _, key) = owned_service_fixture(Default::default());
    session.seal_external_sources();
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.tasks.tickets[0];
    session.close_owner(caller.owner, &mut host).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().state, RunState::Running);
    assert_eq!(
        session
            .complete_service_task(ticket, Ok(Default::default()))
            .unwrap(),
        ServiceCompletion::Detached
    );
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().state, RunState::Completed);
}

#[test]
fn runtime_directory_lists_exact_owners_and_only_explicit_public_properties() {
    let mut ids = SequenceIdGenerator::new(76_100_000);
    let (original, variable, _, _) = counter(&mut ids);
    let mut program = (*original).clone();
    let private = ids.generate();
    program.variables.insert(
        private,
        (ValueType::Str, Value::Str("private secret".into())),
    );
    let export = ids.generate();
    let output = ids.generate();
    program.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: PublicInterfaceSignature {
                declaration_source: None,
                required_types: Default::default(),
                required_import_types: Default::default(),
                required_library_types: vec![],
                qualified: QualifiedInterface {
                    project: program.owner.project,
                    owner_asset: program.owner.resource,
                    definition: program.owner.definition,
                    export,
                },
                kind: InterfaceKind::Property,
                inputs: vec![],
                outputs: vec![PortDeclaration {
                    id: output,
                    name: "value".into(),
                    data_type: PinType::Integer,
                }],
            },
            implementation: CompiledPublicImplementation::Property { variable },
        },
    );
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let mut host = NullHost;
    let handle = session
        .register_instance(owner, Arc::new(program), Default::default(), &host)
        .unwrap();
    let directory = session.observe_owners();
    assert_eq!(directory.len(), 1);
    assert_eq!(directory[0].handle, owner);
    assert_eq!(directory[0].instances, vec![handle]);
    assert_eq!(
        session.observe_public_interfaces(handle).unwrap()[0].property,
        None
    );
    session.mount_owner(owner, &mut host).unwrap();
    let public = session.observe_public_interfaces(handle).unwrap();
    assert_eq!(public.len(), 1);
    assert_eq!(public[0].signature.qualified.export, export);
    assert_eq!(public[0].property, Some(Value::Int(0)));
    session.close_owner(owner, &mut host).unwrap();
    assert!(session.observe_owners().is_empty());
    assert!(session.observe_public_interfaces(handle).is_err());
}

#[test]
fn service_allocation_reservation_precedes_effect_and_pending_reply_later_drains() {
    let (mut session, mut host, _, caller, _, key) = owned_service_fixture(Default::default());
    session.limits.live_bytes = session.live_bytes() + 128;
    let error = session.start(caller, key, Default::default()).unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(session.observe().tasks, 0);
    assert_eq!(session.scheduler.ready_count(), 0);
    assert!(host.tasks.tickets.is_empty());
    session.limits.live_bytes = RunLimits::default().live_bytes;
    session.start(caller, key, Default::default()).unwrap();
    // The original 128-byte effect headroom starts after the private VM is charged.
    session.limits.live_bytes = session.live_bytes() + 128;
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert!(host.tasks.tickets.is_empty());
    assert_eq!(session.observe().service_waits, 0);

    let (mut session, mut host, _, caller, variable, key) =
        owned_service_fixture(Default::default());
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.tasks.tickets[0];
    session.mark_source_stale();
    session.limits.ready_items = 1;
    session.scheduler.enqueue(
        caller.owner.owner,
        crate::scheduler::ReadyWork {
            task: cell_id::SystemIdGenerator.generate(),
            resume: None,
        },
    );
    assert_eq!(
        session
            .complete_service_task(
                ticket,
                Ok(BTreeMap::from([("ok".into(), Value::Bool(true))]))
            )
            .unwrap(),
        ServiceCompletion::Pending
    );
    drain(&mut session, &mut host);
    assert_eq!(
        session.variable(caller, variable).unwrap(),
        Value::Bool(true)
    );
    assert_eq!(session.observe().service_waits, 0);
    assert!(session.observe().source_stale);
}

#[test]
fn two_accepted_services_from_one_origin_survive_its_retirement_independently() {
    let (mut session, mut host, application, caller, _, key) =
        owned_service_fixture(Default::default());
    session.start(caller, key, Default::default()).unwrap();
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.tasks.tickets.len(), 2);
    let tickets = host.tasks.tickets.clone();
    assert_eq!(session.observe().service_waits, 2);
    session.close_owner(caller.owner, &mut host).unwrap();
    assert_eq!(session.observe().service_waits, 2);
    assert_eq!(
        host.dispositions,
        vec![
            (tickets[0], CancelDisposition::DetachReceipt),
            (tickets[1], CancelDisposition::DetachReceipt)
        ]
    );
    assert!(host.tasks.cancelled.is_empty());
    for ticket in tickets {
        assert_eq!(
            session.service_wait(ticket).unwrap().application,
            application
        );
        assert_eq!(
            session
                .complete_service_task(ticket, Ok(Default::default()))
                .unwrap(),
            ServiceCompletion::Detached
        );
    }
    assert_eq!(session.observe().service_waits, 0);
}

#[test]
fn same_slice_argument_allocation_is_observed_before_service_effect_reservation() {
    struct AllocHost {
        application: OwnerHandle,
        spec: HostOperationSpec,
        effects: usize,
    }
    impl HostDispatcher for AllocHost {
        fn task_lifetime(&self, _: &InvocationScope, _: HostOperation) -> HostTaskLifetime {
            HostTaskLifetime::Application(self.application)
        }
        fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
            (operation == self.spec.operation).then(|| self.spec.clone())
        }
        fn begin_task(
            &mut self,
            scope: &InvocationScope,
            _: &EffectCallId,
            _: HostOperation,
            _: HostValues,
        ) -> Result<HostTaskHandle, String> {
            self.effects += 1;
            Ok(HostTaskHandle {
                instance: scope.instance,
                task: cell_id::SystemIdGenerator.generate(),
                generation: 1,
            })
        }
    }
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let application = session.create_owner(OwnerKind::Application, None).unwrap();
    let mut host = AllocHost {
        application,
        spec: HostOperationSpec {
            operation: HostOperation::UiCreate,
            version: 1,
            kind: HostOperationKind::Task,
            inputs: vec![HostParameter {
                name: "text".into(),
                ty: ValueType::Str,
                object_kind: None,
            }],
            outputs: vec![],
        },
        effects: 0,
    };
    session.mount_owner(application, &mut host).unwrap();
    let mut ids = SequenceIdGenerator::new(76_200_000);
    let mut program = CompiledProgram::new(owner(&mut ids));
    program.required_specs.push(host.spec.clone());
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "payload",
        NodeKind::Const {
            value: Value::Str("x".repeat(4096)),
        },
    ));
    graph.add_node(Node::new(
        "host",
        NodeKind::HostTask {
            operation: HostOperation::UiCreate,
            inputs: BTreeMap::from([("text".into(), ValueType::Str)]),
            outputs: Default::default(),
        },
    ));
    graph.connect("payload", "out", "host", "text").unwrap();
    graph.connect_execution("begin", "then", "host").unwrap();
    let key = entry(&mut ids, &mut program, graph, "begin");
    let owner = session
        .create_owner(OwnerKind::Ui, Some(application))
        .unwrap();
    let caller = session
        .register_instance(owner, Arc::new(program), Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    session.start(caller, key, Default::default()).unwrap();
    // Enough for service metadata alone, insufficient for the argument charged this slice.
    session.limits.live_bytes = session.live_bytes() + 1024;
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.effects, 0);
    assert_eq!(session.observe().service_waits, 0);
    assert!(session.inflight_allocation.is_none());
    assert!(
        session
            .observe()
            .diagnostics
            .iter()
            .any(|error| error.message.contains("reservation")
                || error.message.contains("allocation"))
    );
}

#[test]
fn stopping_application_cancels_detached_service_even_when_origin_owner_is_already_gone() {
    let (mut session, mut host, application, caller, _, key) =
        owned_service_fixture(Default::default());
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.tasks.tickets[0];
    session.close_owner(caller.owner, &mut host).unwrap();
    assert!(!session.service_wait(ticket).unwrap().receipt_attached);
    session.close_owner(application, &mut host).unwrap();
    assert_eq!(
        host.dispositions,
        vec![
            (ticket, CancelDisposition::DetachReceipt),
            (ticket, CancelDisposition::CancelWork)
        ]
    );
    assert_eq!(host.tasks.cancelled, vec![ticket]);
    assert_eq!(session.observe().service_waits, 0);
    assert!(session.service_wait(ticket).is_err());
    assert!(
        session
            .complete_service_task(ticket, Ok(Default::default()))
            .is_err()
    );
}

#[derive(Default)]
struct MessageHost {
    batches: Vec<Vec<RuntimeMessage>>,
}
impl HostDispatcher for MessageHost {
    fn publish_messages(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        assert!(
            messages
                .iter()
                .all(|message| message.scope == *scope && message.call == *call)
        );
        self.batches.push(messages);
        Ok(())
    }
}
fn message_fixture() -> (
    RunSession,
    InstanceHandle,
    VariableId,
    EntryKey,
    SourceLocation,
) {
    let mut ids = SequenceIdGenerator::new(76_300_000);
    let mut program = CompiledProgram::new(owner(&mut ids));
    let variable = ids.generate();
    program
        .variables
        .insert(variable, (ValueType::Str, Value::Str(String::new())));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new("print", NodeKind::PrintString));
    for (name, value) in [
        ("in", Value::Str("private runtime text".into())),
        ("print_to_screen", Value::Bool(true)),
        ("print_to_log", Value::Bool(true)),
        ("text_color", Value::Color([0.2, 0.3, 0.4, 1.])),
        ("duration", Value::Float(2.5)),
        ("key", Value::Name("private runtime key".into())),
    ] {
        let node = format!("value_{name}");
        graph.add_node(Node::new(&node, NodeKind::Const { value }));
        graph.connect(&node, "out", "print", name).unwrap();
    }
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Str,
        },
    ));
    graph.connect("print", "out", "set", "value").unwrap();
    graph.connect_execution("begin", "then", "print").unwrap();
    graph.connect_execution("print", "then", "set").unwrap();
    let key = entry(&mut ids, &mut program, graph, "begin");
    let graph = program.entries[&key].graph;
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
        .insert((graph, "print".into()), source.clone());
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let handle = instance(
        &mut session,
        &mut MessageHost::default(),
        OwnerKind::Ui,
        Arc::new(program),
    );
    (session, handle, variable, key, source)
}
fn direct_messages(
    session: &mut RunSession,
    instance: InstanceHandle,
    key: EntryKey,
    source: SourceLocation,
) -> (InvocationScope, EffectCallId, Vec<RuntimeMessage>) {
    let task = session.start(instance, key, Default::default()).unwrap();
    let scope = session.scheduler.tasks[&task].scope;
    let call = EffectCallId {
        invocation: scope.invocation,
        frame: cell_id::SystemIdGenerator.generate(),
        node: "print".into(),
        ordinal: 1,
    };
    let screen = RuntimeMessage {
        scope,
        call: call.clone(),
        source,
        channel: RuntimeMessageChannel::Screen,
        text: "private runtime text".into(),
        color: [1.; 4],
        duration: Duration::from_secs(2),
        key: Some("private runtime key".into()),
    };
    let mut console = screen.clone();
    console.channel = RuntimeMessageChannel::Console;
    console.key = None;
    (scope, call, vec![screen, console])
}

#[test]
fn print_string_routes_atomic_screen_console_batch_once_across_tiny_vm_slices() {
    let (mut session, instance, variable, key, source) = message_fixture();
    session.limits.owner_slice_steps = 1;
    let mut host = MessageHost::default();
    session.start(instance, key, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(host.batches.len(), 1);
    assert_eq!(host.batches[0].len(), 2);
    let screen = &host.batches[0][0];
    assert_eq!(screen.channel, RuntimeMessageChannel::Screen);
    assert_eq!(screen.source, source);
    assert_eq!(screen.text, "private runtime text");
    assert_eq!(screen.key.as_deref(), Some("private runtime key"));
    assert_eq!(screen.color, [0.2, 0.3, 0.4, 1.]);
    assert_eq!(screen.duration, Duration::from_secs_f64(2.5));
    assert_eq!(host.batches[0][1].channel, RuntimeMessageChannel::Console);
    assert_eq!(
        session.variable(instance, variable).unwrap(),
        Value::Str("private runtime text".into())
    );
    assert!(session.inflight_allocation.is_none());
}

#[test]
fn message_batch_rejects_full_scope_call_or_source_mismatch_without_partial_delivery() {
    let (mut session, instance, _, key, source) = message_fixture();
    let (scope, call, messages) = direct_messages(&mut session, instance, key, source);
    let mut host = MessageHost::default();
    for mismatch in 0..4 {
        let mut batch = messages.clone();
        match mismatch {
            0 => batch[1].scope.invocation = cell_id::SystemIdGenerator.generate(),
            1 => batch[1].call.ordinal += 1,
            2 => batch[1].source.node = Some(cell_id::SystemIdGenerator.generate()),
            _ => {
                batch[1].source.owner.resource =
                    cell_id::SystemIdGenerator.generate::<OwnerId>().into_raw()
            }
        }
        let mut bridge = crate::bridge::RuntimeHost {
            session: &mut session,
            dispatcher: &mut host,
        };
        assert!(Host::publish_messages(&mut bridge, &scope, &call, batch).is_err());
        assert!(host.batches.is_empty());
    }
    let mut forged = scope;
    forged.task = cell_id::SystemIdGenerator.generate();
    let mut batch = messages;
    for message in &mut batch {
        message.scope = forged;
    }
    let mut bridge = crate::bridge::RuntimeHost {
        session: &mut session,
        dispatcher: &mut host,
    };
    assert!(Host::publish_messages(&mut bridge, &forged, &call, batch).is_err());
    assert!(host.batches.is_empty());
}

#[test]
fn message_whole_batch_budget_and_invalid_metadata_fail_before_sink_acceptance() {
    let (mut session, instance, _, key, source) = message_fixture();
    let (scope, call, messages) = direct_messages(&mut session, instance, key, source);
    let mut host = MessageHost::default();
    let one = messages[0].byte_len() + std::mem::size_of::<RuntimeMessage>();
    session.limits.event_bytes = one + 1;
    {
        let mut bridge = crate::bridge::RuntimeHost {
            session: &mut session,
            dispatcher: &mut host,
        };
        assert!(Host::publish_messages(&mut bridge, &scope, &call, messages.clone()).is_err());
    }
    assert!(host.batches.is_empty());
    session.limits.event_bytes = RunLimits::default().event_bytes;
    session.limits.live_bytes = session.live_bytes() + one + 1;
    {
        let mut bridge = crate::bridge::RuntimeHost {
            session: &mut session,
            dispatcher: &mut host,
        };
        assert!(Host::publish_messages(&mut bridge, &scope, &call, messages.clone()).is_err());
    }
    assert!(host.batches.is_empty());
    session.limits.live_bytes = RunLimits::default().live_bytes;
    let mut malformed = messages;
    malformed[1].color[0] = f32::NAN;
    let mut bridge = crate::bridge::RuntimeHost {
        session: &mut session,
        dispatcher: &mut host,
    };
    assert!(Host::publish_messages(&mut bridge, &scope, &call, malformed).is_err());
    assert!(host.batches.is_empty());
}

#[test]
fn retired_message_scope_is_rejected_and_debug_never_discloses_text_or_key() {
    let (mut session, instance, _, key, source) = message_fixture();
    let (scope, call, messages) = direct_messages(&mut session, instance, key, source);
    let debug = format!("{:?}", messages);
    assert!(!debug.contains("private runtime text"));
    assert!(!debug.contains("private runtime key"));
    let mut host = MessageHost::default();
    session.close_owner(instance.owner, &mut host).unwrap();
    let mut bridge = crate::bridge::RuntimeHost {
        session: &mut session,
        dispatcher: &mut host,
    };
    assert!(Host::publish_messages(&mut bridge, &scope, &call, messages).is_err());
    assert!(host.batches.is_empty());
}

#[test]
fn debug_stop_world_single_task_step_preserves_other_owner_fifo_and_clock() {
    let mut ids = SequenceIdGenerator::new(98_000_000);
    let (program, var, _, key) = counter(&mut ids);
    let limits = RunLimits {
        owner_slice_steps: 1,
        ..Default::default()
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let task = session.start(a, key, Default::default()).unwrap();
    session.start(b, key, Default::default()).unwrap();
    let mut lease = session
        .debug_pause(
            TaskHandle {
                instance: a,
                task,
                generation: 1,
            },
            42,
        )
        .unwrap();
    for _ in 0..100 {
        let report = session.debug_advance(&lease, &mut host).unwrap();
        lease = report.lease.unwrap();
        if matches!(report.state, DebugTargetState::Paused) {
            break;
        }
    }
    let snapshot = session.debug_frames(&lease, Default::default()).unwrap();
    assert_eq!(snapshot.scope.instance, a);
    assert!(!snapshot.frames.is_empty());
    let original = lease.clone();
    let mut finished = false;
    for _ in 0..200 {
        let report = if lease.core_pause_generation.is_some() {
            session
                .debug_control(&lease, DebugCommand::StepInto, &mut host)
                .unwrap()
        } else {
            session.debug_advance(&lease, &mut host).unwrap()
        };
        if let Some(next) = report.lease {
            lease = next;
        } else {
            finished = true;
            break;
        }
        assert_eq!(session.variable(b, var).unwrap(), Value::Int(0));
        assert_eq!(session.observe().state, RunState::Paused);
    }
    assert!(finished);
    assert_eq!(session.variable(a, var).unwrap(), Value::Int(1));
    assert_eq!(session.variable(b, var).unwrap(), Value::Int(0));
    assert_eq!(session.observe().active_time, Duration::ZERO);
    assert!(session.debug_frames(&original, Default::default()).is_err());
    session.resume().unwrap();
    drain(&mut session, &mut host);
    assert_eq!(session.variable(b, var).unwrap(), Value::Int(1));
}

#[test]
fn debug_variable_snapshots_are_readonly_bounded_and_stale_after_epoch_or_owner_retirement() {
    let mut ids = SequenceIdGenerator::new(98_010_000);
    let (program, var, _, key) = counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let task = session.start(a, key, Default::default()).unwrap();
    let mut lease = session
        .debug_pause(
            TaskHandle {
                instance: a,
                task,
                generation: 1,
            },
            42,
        )
        .unwrap();
    for _ in 0..100 {
        let report = session.debug_advance(&lease, &mut host).unwrap();
        lease = report.lease.unwrap();
        if lease.core_pause_generation.is_some() {
            break;
        }
    }
    let before = session.query_epoch;
    let steps = session.scheduler.tasks[&task].vm.steps_used();
    let vars = session.debug_variables(&lease, 0, 16, 65536).unwrap();
    assert_eq!(vars.values[0].value, Some(Value::Int(0)));
    assert_eq!(session.query_epoch, before);
    assert_eq!(session.scheduler.tasks[&task].vm.steps_used(), steps);
    session.set_variable(a, var, Value::Int(7)).unwrap();
    assert!(session.debug_variables(&lease, 0, 16, 65536).is_err());
    let fresh = session.debug_selection().unwrap();
    assert_eq!(
        session
            .debug_variables(&fresh, 0, 16, 65536)
            .unwrap()
            .values[0]
            .value,
        Some(Value::Int(7))
    );
    let epoch = session.query_epoch;
    let (live, _, _) = session.debug_instance_variables(a, 0, 16, 65536).unwrap();
    assert_eq!(live[0].value, Some(Value::Int(7)));
    assert_eq!(session.query_epoch, epoch);
    assert!(session.debug_instance_variables(a, 0, 0, 65536).is_err());
    session.close_owner(a.owner, &mut host).unwrap();
    assert!(session.debug_instance_variables(a, 0, 16, 65536).is_err());
    assert!(session.debug_variables(&fresh, 0, 16, 65536).is_err());
}

fn public_task_fixture(
    ids: &mut SequenceIdGenerator,
) -> (
    RunSession,
    NullHost,
    InstanceHandle,
    InstanceHandle,
    VariableId,
    VariableId,
    EntryKey,
) {
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let target_owner = owner(ids);
    let caller_owner = owner(ids);
    let export = ids.generate();
    let import = ids.generate();
    let in_a = ids.generate();
    let in_b = ids.generate();
    let out_a = ids.generate();
    let out_b = ids.generate();
    let target_var = ids.generate();
    let caller_var = ids.generate();
    let signature = PublicInterfaceSignature {
        declaration_source: None,
        required_types: vec![],
        required_import_types: vec![],
        required_library_types: vec![],
        qualified: QualifiedInterface {
            project: target_owner.project,
            owner_asset: target_owner.resource,
            definition: target_owner.definition,
            export,
        },
        kind: InterfaceKind::Task,
        inputs: vec![
            PortDeclaration {
                id: in_a,
                name: "a".into(),
                data_type: PinType::Integer,
            },
            PortDeclaration {
                id: in_b,
                name: "b".into(),
                data_type: PinType::Integer,
            },
        ],
        outputs: vec![
            PortDeclaration {
                id: out_a,
                name: "sum".into(),
                data_type: PinType::Integer,
            },
            PortDeclaration {
                id: out_b,
                name: "other".into(),
                data_type: PinType::Integer,
            },
        ],
    };
    let mut target = CompiledProgram::new(target_owner);
    target
        .variables
        .insert(target_var, (ValueType::Int, Value::Int(0)));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "a",
        NodeKind::Input {
            name: in_a.to_string(),
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "b",
        NodeKind::Input {
            name: in_b.to_string(),
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new("sum", NodeKind::Add));
    graph.add_node(Node::new("delay", NodeKind::Delay));
    graph.add_node(Node::new(
        "duration",
        NodeKind::Const {
            value: Value::Float(0.5),
        },
    ));
    graph
        .connect("duration", "out", "delay", "duration")
        .unwrap();
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable: target_var,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: [
                (out_a.to_string(), ValueType::Int),
                (out_b.to_string(), ValueType::Int),
            ]
            .into(),
        },
    ));
    graph.connect("a", "out", "sum", "lhs").unwrap();
    graph.connect("b", "out", "sum", "rhs").unwrap();
    graph.connect("sum", "sum", "set", "value").unwrap();
    graph
        .connect("sum", "sum", "return", &out_a.to_string())
        .unwrap();
    graph
        .connect("b", "out", "return", &out_b.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "delay").unwrap();
    graph
        .connect_execution("delay", "completed", "set")
        .unwrap();
    graph.connect_execution("set", "then", "return").unwrap();
    let graph_id = ids.generate();
    let task_key = EntryKey::Task(export);
    target.graphs.insert(graph_id, Arc::new(graph));
    target.entries.insert(
        task_key,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: signature
                .inputs
                .iter()
                .map(|p| EntryPort {
                    id: p.id,
                    name: p.name.clone(),
                    ty: ValueType::Int,
                })
                .collect(),
            outputs: signature
                .outputs
                .iter()
                .map(|p| EntryPort {
                    id: p.id,
                    name: p.name.clone(),
                    ty: ValueType::Int,
                })
                .collect(),
        },
    );
    target.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Entry { entry: task_key },
        },
    );
    let resource = FrozenResourceRef {
        project: target_owner.project,
        resource: target_owner.resource,
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    };
    session.freeze_resources(vec![resource]).unwrap();
    let target_handle = session.create_owner(OwnerKind::Ui, None).unwrap();
    let target_instance = session
        .register_instance(target_handle, Arc::new(target), Default::default(), &host)
        .unwrap();
    session
        .attach_source_resource(target_instance, resource)
        .unwrap();
    session.mount_owner(target_handle, &mut host).unwrap();
    let mut caller = CompiledProgram::new(caller_owner);
    caller
        .variables
        .insert(caller_var, (ValueType::Int, Value::Int(0)));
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
            value: Value::Handle(RuntimeHandle::Instance(target_instance)),
        },
    ));
    graph.add_node(Node::new(
        "a",
        NodeKind::Const {
            value: Value::Int(2),
        },
    ));
    graph.add_node(Node::new(
        "b",
        NodeKind::Const {
            value: Value::Int(3),
        },
    ));
    graph.add_node(Node::new(
        "call",
        NodeKind::PublicCall {
            import,
            inputs: [
                ("target".into(), ValueType::Handle),
                (in_a.to_string(), ValueType::Int),
                (in_b.to_string(), ValueType::Int),
            ]
            .into(),
            outputs: [
                (out_a.to_string(), ValueType::Int),
                (out_b.to_string(), ValueType::Int),
            ]
            .into(),
        },
    ));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable: caller_var,
            ty: ValueType::Int,
        },
    ));
    graph.connect("target", "out", "call", "target").unwrap();
    graph
        .connect("a", "out", "call", &in_a.to_string())
        .unwrap();
    graph
        .connect("b", "out", "call", &in_b.to_string())
        .unwrap();
    graph
        .connect("call", &out_a.to_string(), "set", "value")
        .unwrap();
    graph.connect_execution("begin", "then", "call").unwrap();
    graph.connect_execution("call", "completed", "set").unwrap();
    let caller_entry = entry(ids, &mut caller, graph, "begin");
    let caller_instance = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(caller));
    (
        session,
        host,
        caller_instance,
        target_instance,
        caller_var,
        target_var,
        caller_entry,
    )
}
#[test]
fn async_public_task_uses_target_fifo_stable_multiports_pause_and_real_causal_link() {
    let mut ids = SequenceIdGenerator::new(98_100_000);
    let (mut session, mut host, caller, target, caller_var, target_var, key) =
        public_task_fixture(&mut ids);
    session.start(caller, key, Default::default()).unwrap();
    for _ in 0..10 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if session.scheduler.timers.len() == 1 {
            break;
        }
    }
    let links = session.observe_public_calls();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].caller.instance, caller);
    assert_eq!(links[0].target.instance, target);
    assert!(links[0].caller_effect.is_some());
    assert_ne!(links[0].caller.invocation, links[0].target.invocation);
    session.pause().unwrap();
    session.tick(Duration::from_secs(2), &mut host).unwrap();
    assert_eq!(session.variable(target, target_var).unwrap(), Value::Int(0));
    session.resume().unwrap();
    session
        .tick(Duration::from_secs_f64(0.6), &mut host)
        .unwrap();
    drain(&mut session, &mut host);
    assert_eq!(session.variable(caller, caller_var).unwrap(), Value::Int(5));
    assert_eq!(session.variable(target, target_var).unwrap(), Value::Int(5));
    assert!(session.observe_public_calls().is_empty());
    assert!(session.scheduler.host_tickets.is_empty());
    assert!(
        session.observe().diagnostics.is_empty(),
        "{:?}",
        session.observe().diagnostics
    );
}
#[test]
fn closing_public_task_caller_cancels_foreign_callee_timer_without_running_it() {
    let mut ids = SequenceIdGenerator::new(98_110_000);
    let (mut session, mut host, caller, target, _, target_var, key) = public_task_fixture(&mut ids);
    session.start(caller, key, Default::default()).unwrap();
    for _ in 0..10 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if session.scheduler.timers.len() == 1 {
            break;
        }
    }
    session.close_owner(caller.owner, &mut host).unwrap();
    assert!(session.observe_public_calls().is_empty());
    assert!(session.scheduler.timers.is_empty());
    assert!(session.scheduler.host_tickets.is_empty());
    session.tick(Duration::from_secs(1), &mut host).unwrap();
    assert_eq!(session.variable(target, target_var).unwrap(), Value::Int(0));
}

#[derive(Default)]
struct DebugInstallHost {
    pending: Option<DebugInstallIdentity>,
    commands: usize,
    mounts: usize,
}
impl HostDispatcher for DebugInstallHost {
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        builtin_operation_specs()
            .into_iter()
            .find(|spec| spec.operation == operation)
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        self.commands += 1;
        self.pending = Some(DebugInstallIdentity {
            scope: *scope,
            call: call.clone(),
            ticket: None,
        });
        Ok(Default::default())
    }
    fn safe_point_required(&self) -> bool {
        self.pending.is_some()
    }
    fn debug_install_identity(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
    ) -> Result<Option<DebugInstallIdentity>, String> {
        Ok(self
            .pending
            .as_ref()
            .filter(|pending| pending.scope == *scope && pending.call == *call)
            .cloned())
    }
    fn mount_owner(&mut self, _: OwnerHandle) -> Result<(), String> {
        self.mounts += 1;
        Ok(())
    }
}
fn debug_install_fixture() -> (
    RunSession,
    DebugInstallHost,
    InstanceHandle,
    TaskId,
    DebugTaskLease,
    DebugInstallPermit,
) {
    let mut ids = SequenceIdGenerator::new(98_120_000);
    let mut program = CompiledProgram::new(owner(&mut ids));
    let spec = builtin_operation_specs()
        .into_iter()
        .find(|spec| spec.operation == HostOperation::RuntimeLog)
        .unwrap();
    program.required_specs.push(spec.clone());
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "text",
        NodeKind::Const {
            value: Value::Str("test-only".into()),
        },
    ));
    graph.add_node(Node::new(
        "effect",
        NodeKind::HostCommand {
            operation: HostOperation::RuntimeLog,
            inputs: spec
                .inputs
                .iter()
                .map(|p| (p.name.clone(), p.ty.clone()))
                .collect(),
            outputs: Default::default(),
        },
    ));
    graph.connect("text", "out", "effect", "value").unwrap();
    graph.connect_execution("begin", "then", "effect").unwrap();
    let key = entry(&mut ids, &mut program, graph, "begin");
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = DebugInstallHost::default();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(program));
    let task = session.start(instance, key, Default::default()).unwrap();
    let mut lease = session
        .debug_pause(
            TaskHandle {
                instance,
                task,
                generation: 1,
            },
            91,
        )
        .unwrap();
    let mut permit = None;
    for _ in 0..32 {
        let report = if lease.core_pause_generation.is_some() {
            session
                .debug_control(&lease, DebugCommand::StepInto, &mut host)
                .unwrap()
        } else {
            session.debug_advance(&lease, &mut host).unwrap()
        };
        lease = report.lease.unwrap();
        if report.install.is_some() {
            permit = report.install;
            break;
        }
    }
    let permit = permit.expect("actual accepted effect must issue sealed permit");
    (session, host, instance, task, lease, permit)
}
#[test]
fn debug_install_permit_is_exact_single_use_and_never_resumes_other_tasks() {
    let (mut session, mut host, instance, task, lease, permit) = debug_install_fixture();
    assert_eq!(host.commands, 1);
    assert_eq!(permit.identity().scope.instance, instance);
    assert_eq!(permit.lease().host_generation, 91);
    let before = session.scheduler.tasks[&task].vm.steps_used();
    assert!(
        session
            .debug_pause(
                TaskHandle {
                    instance,
                    task,
                    generation: 1
                },
                92
            )
            .is_err()
    );
    assert!(
        session
            .set_debug_policy(instance, DebugPolicy::default())
            .is_err()
    );
    assert!(session.resume().is_err());
    assert!(
        session
            .debug_control(&lease, DebugCommand::StepInto, &mut host)
            .is_err()
    );
    assert_eq!(session.scheduler.tasks[&task].vm.steps_used(), before);
    let candidate = session
        .create_owner(OwnerKind::Ui, Some(instance.owner))
        .unwrap();
    assert!(session.mount_owner(candidate, &mut host).is_err());
    let original_mounts = host.mounts;
    session
        .with_debug_install(permit, |session| {
            session.mount_owner(candidate, &mut host)?;
            host.pending = None;
            Ok(())
        })
        .unwrap();
    assert_eq!(session.observe().state, RunState::Paused);
    assert_eq!(host.mounts, original_mounts + 1);
    assert_eq!(host.commands, 1);
    let fresh = session.debug_selection().unwrap();
    for _ in 0..32 {
        let report = if fresh.core_pause_generation.is_some() {
            session
                .debug_control(
                    &session.debug_selection().unwrap(),
                    DebugCommand::StepInto,
                    &mut host,
                )
                .unwrap()
        } else {
            session
                .debug_advance(&session.debug_selection().unwrap(), &mut host)
                .unwrap()
        };
        if report.lease.is_none() {
            break;
        }
    }
    assert_eq!(host.commands, 1);
    assert_eq!(session.observe().state, RunState::Paused);
}

#[test]
fn failed_selected_install_retires_only_selected_invocation_and_keeps_run_paused() {
    let (mut session, mut host, instance, task, _, permit) = debug_install_fixture();
    let identity = permit.identity().clone();
    assert!(!session.debug_is_installing(&identity));
    let failure = session
        .with_debug_install(permit, |session| {
            assert!(session.debug_is_installing(&identity));
            Err::<(), _>(RuntimeError::new(
                RuntimeErrorKind::Host,
                "candidate install refused",
            ))
        })
        .unwrap_err();
    assert_eq!(failure.kind, RuntimeErrorKind::Host);
    assert!(!session.debug_is_installing(&identity));
    assert_eq!(session.observe().state, RunState::Paused);
    assert!(!session.scheduler.tasks.contains_key(&task));
    assert!(session.debug_selection().is_none());
    assert!(session.instance(instance).is_ok());
    host.pending = None;
    session.resume().unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.commands, 1);
}
#[test]
fn debug_waiting_keeps_real_delay_and_frame_lease_without_advancing_clock() {
    let mut ids = SequenceIdGenerator::new(98_130_000);
    let (mut session, mut host, caller, target, _, target_var, key) = public_task_fixture(&mut ids);
    session.start(caller, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let task = session
        .scheduler
        .tasks
        .values()
        .find(|task| task.scope.instance == target)
        .unwrap()
        .scope
        .task;
    let lease = session
        .debug_pause(
            TaskHandle {
                instance: target,
                task,
                generation: 1,
            },
            123,
        )
        .unwrap();
    let snapshot = session.debug_frames(&lease, Default::default()).unwrap();
    assert!(!snapshot.frames.is_empty());
    let frame = DebugFrameLease {
        task: lease.clone(),
        frame: snapshot.frames[0].frame,
    };
    assert_eq!(
        session
            .debug_frame(&frame, Default::default())
            .unwrap()
            .frame,
        frame.frame
    );
    let forged = DebugFrameLease {
        frame: ids.generate(),
        ..frame.clone()
    };
    assert!(session.debug_frame(&forged, Default::default()).is_err());
    let before = session.observe().active_time;
    let report = session
        .debug_control(&lease, DebugCommand::StepInto, &mut host)
        .unwrap();
    assert!(matches!(report.state, DebugTargetState::Waiting));
    assert_eq!(report.steps, 0);
    assert_eq!(session.observe().active_time, before);
    assert_eq!(session.variable(target, target_var).unwrap(), Value::Int(0));
    assert!(session.debug_frame(&frame, Default::default()).is_err());
    let fresh = session.debug_selection().unwrap();
    assert!(
        !session
            .debug_frames(&fresh, Default::default())
            .unwrap()
            .frames
            .is_empty()
    );
    session
        .debug_control(&fresh, DebugCommand::Continue, &mut host)
        .unwrap();
    session.tick(Duration::from_secs(1), &mut host).unwrap();
    assert_eq!(session.variable(target, target_var).unwrap(), Value::Int(5));
}

#[test]
fn panicking_selected_install_clears_temporary_capability_without_replaying_effect() {
    let (mut session, mut host, instance, task, _, permit) = debug_install_fixture();
    let identity = permit.identity().clone();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = session.with_debug_install::<()>(permit, |session| {
            assert!(session.debug_is_installing(&identity));
            panic!("fixture installation panic");
        });
    }));
    assert!(failed.is_err());
    assert!(!session.debug_is_installing(&identity));
    assert_eq!(session.observe().state, RunState::Paused);
    assert!(!session.scheduler.tasks.contains_key(&task));
    assert!(session.instance(instance).is_ok());
    host.pending = None;
    session.resume().unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.commands, 1);
}

#[test]
fn closing_foreign_public_task_target_returns_failure_and_reclaims_waiting_caller() {
    let mut ids = SequenceIdGenerator::new(98_140_000);
    let (mut session, mut host, caller, target, caller_var, _, key) = public_task_fixture(&mut ids);
    session.start(caller, key, Default::default()).unwrap();
    for _ in 0..10 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if !session.scheduler.timers.is_empty() {
            break;
        }
    }
    session.close_owner(target.owner, &mut host).unwrap();
    drain(&mut session, &mut host);
    assert_eq!(session.variable(caller, caller_var).unwrap(), Value::Int(0));
    assert!(session.observe_public_calls().is_empty());
    assert!(session.scheduler.timers.is_empty());
    assert!(session.scheduler.host_tickets.is_empty());
    assert!(
        session
            .observe()
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("public target closed"))
    );
}

#[test]
fn debug_policy_preflight_failure_does_not_arm_an_earlier_vm() {
    let mut ids = SequenceIdGenerator::new(98_100_000);
    let (program, var, _, key) = counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    session.start(instance, key, Default::default()).unwrap();
    session.start(instance, key, Default::default()).unwrap();
    let last = *session.scheduler.tasks.keys().last().unwrap();
    let task = session.scheduler.tasks.get_mut(&last).unwrap();
    task.vm = ProgramInvocation::new_synchronous(
        program,
        key,
        task.scope,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let generation = session.debug.generation;
    assert!(
        session
            .set_debug_policy(
                instance,
                DebugPolicy {
                    stop_on_entry: true,
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert_eq!(session.debug.generation, generation);
    assert!(session.debug.policies.is_empty());
    drain(&mut session, &mut host);
    assert_ne!(session.observe().state, RunState::Paused);
    assert_eq!(session.variable(instance, var).unwrap(), Value::Int(2));
}

fn finish_request_granularity_step(
    session: &mut RunSession,
    host: &mut dyn HostDispatcher,
    mut report: DebugAdvanceReport,
) -> DebugAdvanceReport {
    for _ in 0..64 {
        let Some(lease) = report.lease.as_ref() else {
            return report;
        };
        if lease.core_pause_generation.is_some() {
            return report;
        }
        assert!(report.install.is_none());
        report = session.debug_advance(lease, host).unwrap();
    }
    panic!("debug request did not finish within the fixture budget");
}

#[test]
fn breakpoint_last_source_removed_node_request_and_legacy_checkpoint_diverge_correctly() {
    for explicit_node in [false, true] {
        let mut ids = SequenceIdGenerator::new(99_100_000);
        let (program, variable, key, site) = debug_source_counter(&mut ids);
        let source = program.definition_source.unwrap();
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        let mut host = NullHost;
        session
            .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
            .unwrap();
        let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
        session.start(handle, key, Default::default()).unwrap();
        let old = await_source_breakpoint(&mut session, &mut host);
        session.set_debug_source_policies(Vec::new()).unwrap();
        let fresh = session.debug_selection().unwrap();
        assert_eq!(fresh.core_pause_generation, old.core_pause_generation);
        assert_eq!(
            session.debug_policy(handle).unwrap().granularity,
            DebugGranularity::Checkpoint
        );
        assert!(
            session
                .debug_control_with_granularity(
                    &old,
                    DebugCommand::StepOver,
                    DebugGranularity::Node,
                    &mut host
                )
                .is_err()
        );
        assert_eq!(session.debug_selection(), Some(fresh.clone()));
        let report = if explicit_node {
            session
                .debug_control_with_granularity(
                    &fresh,
                    DebugCommand::StepOver,
                    DebugGranularity::Node,
                    &mut host,
                )
                .unwrap()
        } else {
            session
                .debug_control(&fresh, DebugCommand::StepOver, &mut host)
                .unwrap()
        };
        let report = finish_request_granularity_step(&mut session, &mut host, report);
        if explicit_node {
            assert!(matches!(report.state, DebugTargetState::Completed));
        } else {
            let lease = report.lease.unwrap();
            let snapshot = session.debug_frames(&lease, Default::default()).unwrap();
            assert_eq!(snapshot.pause.cursor.source, site);
            assert_eq!(snapshot.pause.cursor.phase, DebugPhase::AfterEffect);
        }
        assert!(session.debug.policies.is_empty());
        assert!(session.debug.source_policies.is_empty());
        assert_eq!(session.variable(handle, variable).unwrap(), Value::Int(1));
    }
}

#[test]
fn breakpoint_node_request_leaves_existing_and_future_source_inheritance_intact() {
    let mut ids = SequenceIdGenerator::new(99_110_000);
    let (program, variable, key, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    session
        .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
        .unwrap();
    let existing = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    session.start(existing, key, Default::default()).unwrap();
    await_source_breakpoint(&mut session, &mut host);
    session.set_debug_source_policies(Vec::new()).unwrap();
    let lease = session.debug_selection().unwrap();
    let report = session
        .debug_control_with_granularity(
            &lease,
            DebugCommand::StepOver,
            DebugGranularity::Node,
            &mut host,
        )
        .unwrap();
    let report = finish_request_granularity_step(&mut session, &mut host, report);
    assert!(matches!(report.state, DebugTargetState::Completed));
    assert!(session.debug.policies.is_empty());
    session
        .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
        .unwrap();
    // Completion of an explicitly stepped task keeps Run paused; resume the
    // lifecycle before mounting the future instance. This does not tick a VM.
    session.resume().unwrap();
    let future = instance(&mut session, &mut host, OwnerKind::Ui, program);
    session.start(existing, key, Default::default()).unwrap();
    session.start(future, key, Default::default()).unwrap();
    let mut hits = Vec::new();
    for _ in 0..2 {
        let lease = await_source_breakpoint(&mut session, &mut host);
        let snapshot = session.debug_frames(&lease, Default::default()).unwrap();
        assert_eq!(snapshot.pause.reason, DebugPauseReason::Breakpoint);
        assert_eq!(snapshot.pause.cursor.source, site);
        hits.push(lease.scope.instance);
        session
            .debug_control(&lease, DebugCommand::Continue, &mut host)
            .unwrap();
    }
    hits.sort();
    let mut expected = vec![existing, future];
    expected.sort();
    assert_eq!(hits, expected);
    drain(&mut session, &mut host);
    assert_eq!(session.variable(existing, variable).unwrap(), Value::Int(2));
    assert_eq!(session.variable(future, variable).unwrap(), Value::Int(1));
    assert!(session.debug.policies.is_empty());
}

fn debug_source_counter(
    ids: &mut SequenceIdGenerator,
) -> (Arc<CompiledProgram>, VariableId, EntryKey, SourceLocation) {
    let (program, variable, _, key) = counter(ids);
    let mut program = program.as_ref().clone();
    program.definition_source = Some(DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: program.owner.project,
            resource: program.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published {
                revision: ids.generate::<OwnerId>().into_raw(),
            },
        },
        definition: program.owner.definition,
    });
    let graph = program.entries[&key].graph;
    let site = SourceLocation {
        owner: program.owner,
        graph,
        node: Some(ids.generate()),
        pin: None,
        port: None,
    };
    program
        .sources
        .nodes
        .insert((graph, "set".into()), site.clone());
    program.sources.nodes.insert(
        (graph, "begin".into()),
        SourceLocation {
            node: Some(ids.generate()),
            ..site.clone()
        },
    );
    (Arc::new(program), variable, key, site)
}

fn debug_source_policy(program: &CompiledProgram, site: &SourceLocation) -> DebugPolicy {
    DebugPolicy {
        source: program.definition_source,
        breakpoints: vec![site.clone()],
        granularity: DebugGranularity::Node,
        stop_on_entry: false,
    }
}

fn await_source_breakpoint(
    session: &mut RunSession,
    host: &mut dyn HostDispatcher,
) -> DebugTaskLease {
    for _ in 0..64 {
        session.tick(Duration::ZERO, host).unwrap();
        if let Some(lease) = session.debug_selection() {
            return lease;
        }
    }
    panic!("expected an actual source breakpoint");
}

#[test]
fn debug_source_batch_hits_all_existing_instances_and_exposes_code_sites() {
    let mut ids = SequenceIdGenerator::new(99_010_000);
    let (program, variable, key, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    session.start(a, key, Default::default()).unwrap();
    session.start(b, key, Default::default()).unwrap();
    session
        .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
        .unwrap();
    assert_eq!(session.debug_code_sources(), vec![source]);
    assert_eq!(session.debug_code_source(a).unwrap(), Some(source));
    assert!(
        session
            .debug_sites(b)
            .unwrap()
            .iter()
            .any(|s| { s.source == site && s.definition_source == Some(source) })
    );
    let mut hit = Vec::new();
    for _ in 0..2 {
        let lease = await_source_breakpoint(&mut session, &mut host);
        let pause = session.scheduler.tasks[&lease.scope.task]
            .vm
            .debug_pause()
            .unwrap();
        assert_eq!(pause.reason, DebugPauseReason::Breakpoint);
        assert_eq!(pause.cursor.source, site);
        hit.push(lease.scope.instance);
        session
            .debug_control(&lease, DebugCommand::Continue, &mut host)
            .unwrap();
    }
    hit.sort();
    let mut expected = vec![a, b];
    expected.sort();
    assert_eq!(hit, expected);
    drain(&mut session, &mut host);
    assert_eq!(session.variable(a, variable).unwrap(), Value::Int(1));
    assert_eq!(session.variable(b, variable).unwrap(), Value::Int(1));
}

#[test]
fn debug_source_batch_is_inherited_by_all_registration_paths_before_first_task() {
    let mut ids = SequenceIdGenerator::new(99_020_000);
    let (program, variable, key, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let endpoint = FrozenResourceRef {
        resource: ids.generate::<OwnerId>().into_raw(),
        kind: ResourceKind::Ui,
        ..source.resource
    };
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    session
        .freeze_resources(vec![source.resource, endpoint])
        .unwrap();
    session
        .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
        .unwrap();
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let b = session
        .register_instance_with_bindings(
            b_owner,
            program.clone(),
            Default::default(),
            Default::default(),
            &host,
        )
        .unwrap();
    session.mount_owner(b_owner, &mut host).unwrap();
    let c_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let c = session
        .register_instance_plan(
            c_owner,
            program,
            InstanceBindingPlan {
                binding_owner: BindingOwner {
                    project: endpoint.project,
                    asset: endpoint.resource,
                    slot: ids.generate(),
                },
                endpoint_source: endpoint,
                definition_source: source,
                bindings: Default::default(),
                initial_values: Default::default(),
                variable_bindings: Default::default(),
                imports: Default::default(),
            },
            &host,
        )
        .unwrap();
    session.mount_owner(c_owner, &mut host).unwrap();
    assert_eq!(session.instance(c).unwrap().source_resource, Some(endpoint));
    assert_eq!(session.debug_code_source(c).unwrap(), Some(source));
    for handle in [a, b, c] {
        assert_eq!(
            session.debug_policy(handle).unwrap().breakpoints,
            vec![site.clone()]
        );
        session.start(handle, key, Default::default()).unwrap();
    }
    let mut hits = std::collections::BTreeSet::new();
    for _ in 0..3 {
        let lease = await_source_breakpoint(&mut session, &mut host);
        assert!(hits.insert(lease.scope.instance));
        session
            .debug_control(&lease, DebugCommand::Continue, &mut host)
            .unwrap();
    }
    assert_eq!(hits, [a, b, c].into());
    drain(&mut session, &mut host);
    for handle in [a, b, c] {
        assert_eq!(session.variable(handle, variable).unwrap(), Value::Int(1));
    }
}

#[test]
fn debug_source_batch_never_matches_another_version_or_raw_program() {
    let mut ids = SequenceIdGenerator::new(99_030_000);
    let (program, variable, key, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let mut other = program.as_ref().clone();
    other.definition_source.as_mut().unwrap().resource.version = ResourceVersion::Published {
        revision: ids.generate::<OwnerId>().into_raw(),
    };
    let mut raw = program.as_ref().clone();
    raw.definition_source = None;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    session
        .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
        .unwrap();
    let a = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(other));
    let b = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(raw));
    assert_eq!(session.debug_code_source(b).unwrap(), None);
    for handle in [a, b] {
        assert!(session.debug_policy(handle).unwrap().breakpoints.is_empty());
        assert!(
            session
                .set_debug_policy(handle, debug_source_policy(&program, &site))
                .is_err()
        );
        session.start(handle, key, Default::default()).unwrap();
    }
    drain(&mut session, &mut host);
    assert_ne!(session.observe().state, RunState::Paused);
    for handle in [a, b] {
        assert_eq!(session.variable(handle, variable).unwrap(), Value::Int(1));
    }
}

#[test]
fn debug_source_batch_late_vm_preflight_failure_changes_no_instance_or_generation() {
    let mut ids = SequenceIdGenerator::new(99_040_000);
    let (program, variable, key, site) = debug_source_counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    session.start(a, key, Default::default()).unwrap();
    session.start(b, key, Default::default()).unwrap();
    let last = *session.scheduler.tasks.keys().last().unwrap();
    let task = session.scheduler.tasks.get_mut(&last).unwrap();
    task.vm = ProgramInvocation::new_synchronous(
        program.clone(),
        key,
        task.scope,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let generation = session.debug.generation;
    assert!(
        session
            .set_debug_source_policies(vec![(
                program.definition_source.unwrap(),
                debug_source_policy(&program, &site)
            ),])
            .is_err()
    );
    assert_eq!(session.debug.generation, generation);
    assert!(session.debug.source_policies.is_empty());
    assert!(session.debug.policies.is_empty());
    assert!(session.debug_policy(a).unwrap().breakpoints.is_empty());
    assert!(session.debug_policy(b).unwrap().breakpoints.is_empty());
    drain(&mut session, &mut host);
    assert_ne!(session.observe().state, RunState::Paused);
    assert_eq!(session.variable(a, variable).unwrap(), Value::Int(1));
    assert_eq!(session.variable(b, variable).unwrap(), Value::Int(1));
}

#[test]
fn debug_source_batch_replacement_failure_keeps_previous_batch_and_pause_lease() {
    let mut ids = SequenceIdGenerator::new(99_050_000);
    let (program, variable, key, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let policy = debug_source_policy(&program, &site);
    session
        .set_debug_source_policies(vec![(source, policy.clone())])
        .unwrap();
    session.start(handle, key, Default::default()).unwrap();
    let lease = await_source_breakpoint(&mut session, &mut host);
    let before_steps = session.scheduler.tasks[&lease.scope.task].vm.steps_used();
    let mut invalid = policy.clone();
    invalid.breakpoints[0].node = Some(ids.generate());
    assert!(
        session
            .set_debug_source_policies(vec![(source, invalid)])
            .is_err()
    );
    assert_eq!(session.debug_selection(), Some(lease.clone()));
    session.debug_frames(&lease, Default::default()).unwrap();
    assert_eq!(
        session.debug_policy(handle).unwrap().breakpoints,
        policy.breakpoints
    );
    assert!(
        session
            .set_debug_source_policies(vec![(source, policy.clone()), (source, policy)])
            .is_err()
    );
    assert_eq!(session.debug_selection(), Some(lease.clone()));

    session.set_debug_source_policies(Vec::new()).unwrap();
    assert!(session.debug.source_policies.is_empty());
    assert!(session.debug_policy(handle).unwrap().breakpoints.is_empty());
    assert_eq!(session.observe().state, RunState::Paused);
    assert!(session.debug_frames(&lease, Default::default()).is_err());
    let fresh = session.debug_selection().unwrap();
    assert_ne!(fresh.pause_generation, lease.pause_generation);
    assert_eq!(fresh.core_pause_generation, lease.core_pause_generation);
    session.debug_frames(&fresh, Default::default()).unwrap();
    assert_eq!(
        session.scheduler.tasks[&lease.scope.task].vm.steps_used(),
        before_steps
    );
    session
        .debug_control(&fresh, DebugCommand::Continue, &mut host)
        .unwrap();
    drain(&mut session, &mut host);
    // Clearing also affects a later task and an instance created after replacement.
    let future = instance(&mut session, &mut host, OwnerKind::Ui, program);
    session.start(handle, key, Default::default()).unwrap();
    session.start(future, key, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_ne!(session.observe().state, RunState::Paused);
    assert_eq!(session.variable(handle, variable).unwrap(), Value::Int(2));
    assert_eq!(session.variable(future, variable).unwrap(), Value::Int(1));
}

#[test]
fn debug_source_batch_preserves_explicit_overrides_and_can_restore_inheritance() {
    let mut ids = SequenceIdGenerator::new(99_060_000);
    let (program, _, _, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    session
        .set_debug_policy(handle, DebugPolicy::default())
        .unwrap();
    session
        .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
        .unwrap();
    assert!(session.debug_policy(handle).unwrap().breakpoints.is_empty());
    session.clear_debug_policy_override(handle).unwrap();
    assert_eq!(
        session.debug_policy(handle).unwrap().breakpoints,
        vec![site.clone()]
    );
    session
        .set_debug_policy(handle, debug_source_policy(&program, &site))
        .unwrap();
    session.set_debug_source_policies(Vec::new()).unwrap();
    assert_eq!(
        session.debug_policy(handle).unwrap().breakpoints,
        vec![site]
    );
    session.clear_debug_policy_override(handle).unwrap();
    assert!(session.debug_policy(handle).unwrap().breakpoints.is_empty());
}

#[test]
fn debug_source_budget_and_future_site_failure_publish_nothing() {
    let mut ids = SequenceIdGenerator::new(99_070_000);
    let (program, _, _, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    session.limits.live_bytes = session.live_bytes();
    let generation = session.debug.generation;
    let error = session
        .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(session.debug.generation, generation);
    assert!(session.debug.source_policies.is_empty());
    assert!(session.debug_policy(handle).unwrap().breakpoints.is_empty());

    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut invalid = debug_source_policy(&program, &site);
    invalid.breakpoints[0].node = Some(ids.generate());
    // No program exists yet, so site validation is deferred to registration.
    session
        .set_debug_source_policies(vec![(source, invalid)])
        .unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    assert!(
        session
            .register_instance(owner, program, Default::default(), &host)
            .is_err()
    );
    assert!(session.instances.is_empty());
}

#[test]
fn debug_startup_arm_preserves_node_breakpoints_without_pinning_an_override() {
    let mut ids = SequenceIdGenerator::new(99_080_000);
    let (program, variable, key, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    session
        .set_debug_source_policies(vec![(source, debug_source_policy(&program, &site))])
        .unwrap();
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    session.start(handle, key, Default::default()).unwrap();
    session.arm_debug_startup().unwrap();
    assert!(session.debug.policies.is_empty());
    let policy = session.debug_policy(handle).unwrap();
    assert_eq!(policy.granularity, DebugGranularity::Node);
    assert_eq!(policy.breakpoints, vec![site.clone()]);
    let lease = await_source_breakpoint(&mut session, &mut host);
    let pause = session.scheduler.tasks[&lease.scope.task]
        .vm
        .debug_pause()
        .unwrap();
    assert_eq!(pause.reason, DebugPauseReason::Requested);
    assert_eq!(pause.cursor.runtime_node, "begin");
    session
        .debug_control(&lease, DebugCommand::Continue, &mut host)
        .unwrap();
    let lease = await_source_breakpoint(&mut session, &mut host);
    assert_eq!(
        session.scheduler.tasks[&lease.scope.task]
            .vm
            .debug_pause()
            .unwrap()
            .cursor
            .source,
        site
    );
    session.set_debug_source_policies(Vec::new()).unwrap();
    let fresh = session.debug_selection().unwrap();
    session
        .debug_control(&fresh, DebugCommand::Continue, &mut host)
        .unwrap();
    drain(&mut session, &mut host);
    session.start(handle, key, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert_ne!(session.observe().state, RunState::Paused);
    assert_eq!(session.variable(handle, variable).unwrap(), Value::Int(2));
}

#[test]
fn debug_source_batch_cannot_change_during_exact_installation() {
    let (mut session, _, _, _, lease, _permit) = debug_install_fixture();
    assert!(session.set_debug_source_policies(Vec::new()).is_err());
    assert_eq!(session.debug_selection(), Some(lease));
    assert!(session.debug.source_policies.is_empty());
}

#[test]
fn debug_source_multi_key_failure_preserves_all_previous_policies_and_queued_vms() {
    let mut ids = SequenceIdGenerator::new(99_090_000);
    let (a_program, a_variable, a_key, a_site) = debug_source_counter(&mut ids);
    let (b_program, b_variable, b_key, b_site) = debug_source_counter(&mut ids);
    let a_source = a_program.definition_source.unwrap();
    let b_source = b_program.definition_source.unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, a_program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, b_program.clone());
    session
        .set_debug_source_policies(vec![
            (a_source, debug_source_policy(&a_program, &a_site)),
            (b_source, debug_source_policy(&b_program, &b_site)),
        ])
        .unwrap();
    session.start(a, a_key, Default::default()).unwrap();
    session.start(b, b_key, Default::default()).unwrap();
    let generation = session.debug.generation;
    let mut invalid = debug_source_policy(&b_program, &b_site);
    invalid.breakpoints[0].node = Some(ids.generate());
    assert!(
        session
            .set_debug_source_policies(vec![
                (a_source, DebugPolicy::default()),
                (b_source, invalid),
            ])
            .is_err()
    );
    assert_eq!(session.debug.generation, generation);
    assert_eq!(session.debug.source_policies.len(), 2);
    assert_eq!(session.debug_policy(a).unwrap().breakpoints, vec![a_site]);
    assert_eq!(session.debug_policy(b).unwrap().breakpoints, vec![b_site]);
    // A mismatched tuple key cannot be normalized into another frozen version.
    assert!(
        session
            .set_debug_source_policies(vec![(
                a_source,
                DebugPolicy {
                    source: Some(b_source),
                    ..Default::default()
                }
            ),])
            .is_err()
    );
    assert_eq!(session.debug.generation, generation);
    // Clearing must disarm existing queued VMs, not only future invocations.
    session.set_debug_source_policies(Vec::new()).unwrap();
    drain(&mut session, &mut host);
    assert_ne!(session.observe().state, RunState::Paused);
    assert_eq!(session.variable(a, a_variable).unwrap(), Value::Int(1));
    assert_eq!(session.variable(b, b_variable).unwrap(), Value::Int(1));
}

#[path = "tests/debug_calls_p5.rs"]
mod debug_calls_p5;

#[path = "tests/debug_execution_p6.rs"]
mod debug_execution_p6;

#[path = "library_tests.rs"]
mod library_tests;

#[path = "tests/demand_clock_contract.rs"]
mod demand_clock_contract;

#[path = "tests/timeline_clock.rs"]
mod timeline_clock;

#[test]
fn snapshot_routes_only_new_local_calls_and_commits_all_or_nothing() {
    let mut ids = SequenceIdGenerator::new(7821);
    let (program, var, event, _) = counter(&mut ids);
    let mut host = NullHost;
    let mut session = RunSession::new(
        RunLimits {
            queued_events: 2,
            ..Default::default()
        },
        Default::default(),
    )
    .unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    session.emit(instance, event, Default::default()).unwrap();
    let object = session
        .install_snapshot(instance, Box::new([1]), [event].into())
        .unwrap();
    let seq = session.emit(instance, event, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.snapshot_request(&object).unwrap().unwrap().0, seq);
    let mut other = RunSession::new(Default::default(), Default::default()).unwrap();
    assert!(other.release_snapshot(&object).is_err());
    session.pause().unwrap();
    assert!(
        session
            .complete_snapshot(&object, seq, Some(Box::new([2])), vec![])
            .is_err()
    );
    session.resume().unwrap();
    session.emit(instance, event, Default::default()).unwrap();
    let before = session.events.last_sequence;
    let batch = vec![(event, NamedValues::new()); 2];
    assert_eq!(
        session
            .complete_snapshot(&object, seq, Some(Box::new([2])), batch)
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Budget
    );
    assert_eq!(session.events.last_sequence, before);
    assert_eq!(session.events.events.len(), 1);
    assert_eq!(session.snapshot_state(&object).unwrap(), &[1]);
    session
        .complete_snapshot(
            &object,
            seq,
            Some(Box::new([2])),
            vec![(event, NamedValues::new())],
        )
        .unwrap();
    assert_eq!(session.snapshot_state(&object).unwrap(), &[2]);
    assert!(
        session
            .complete_snapshot(&object, seq, None, vec![])
            .is_err()
    );
    session.release_snapshot(&object).unwrap();
    assert!(session.snapshot_state(&object).is_err());
    drain(&mut session, &mut host);
    assert_eq!(session.variable(instance, var).unwrap(), Value::Int(4));
    let replacement = session
        .install_snapshot(instance, Box::new([3]), [event].into())
        .unwrap();
    assert!(session.snapshot_state(&object).is_err());
    session.close_owner(instance.owner, &mut host).unwrap();
    assert!(session.snapshot_state(&replacement).is_err());
}

#[test]
fn dropped_snapshot_binding_cannot_keep_sealed_run_alive() {
    let mut ids = SequenceIdGenerator::new(7822);
    let (program, _, event, _) = counter(&mut ids);
    let mut host = NullHost;
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Application, program);
    let handle = session
        .install_snapshot(instance, Box::new([1]), [event].into())
        .unwrap();
    session.emit(instance, event, Default::default()).unwrap();
    session.seal_external_sources();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.state(), RunState::Running);
    assert!(session.snapshot_request(&handle).unwrap().is_some());
    drop(handle);
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().queued_events, 0);
    assert_eq!(session.state(), RunState::Completed);
}
