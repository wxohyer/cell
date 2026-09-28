use super::*;
use blueprint::*;
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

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
fn tiny_slices_keep_owner_sync_segment_and_are_fair_to_other_owners() {
    let mut ids = SequenceIdGenerator::new(71_100_000);
    let (program, var, event, _) = counter(&mut ids);
    let mut host = NullHost;
    let mut limits = RunLimits::default();
    limits.frame_steps = 1;
    limits.owner_slice_steps = 1;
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
    let mut limits = RunLimits::default();
    limits.events_per_tick = 1;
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
    let mut limits = RunLimits::default();
    limits.ready_items = 2;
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
    let mut limits = RunLimits::default();
    limits.owners = 1;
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
