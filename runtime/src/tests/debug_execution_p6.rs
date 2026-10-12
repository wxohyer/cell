//! Run-local prepared indexes: read-only observations, bounded retention and
//! atomic registration. No timing thresholds, global counters or author writes.
use super::*;

#[derive(Debug, PartialEq, Eq)]
struct PreparedObservation {
    indexes: usize,
    index_bytes: usize,
    live_bytes: usize,
    instances: usize,
    tasks: usize,
}

fn prepared_observation(session: &RunSession) -> PreparedObservation {
    PreparedObservation {
        indexes: session.prepared_programs.len(),
        index_bytes: session.prepared_index_bytes,
        live_bytes: session.live_bytes(),
        instances: session.instances.len(),
        tasks: session.scheduler.tasks.len(),
    }
}

fn resource(
    ids: &mut SequenceIdGenerator,
    project: cell_id::CellId,
    kind: ResourceKind,
) -> FrozenResourceRef {
    FrozenResourceRef {
        project,
        resource: ids.generate::<OwnerId>().into_raw(),
        kind,
        version: ResourceVersion::Published {
            revision: ids.generate::<OwnerId>().into_raw(),
        },
    }
}

fn bound_program(ids: &mut SequenceIdGenerator) -> (Arc<CompiledProgram>, FrozenResourceRef) {
    let mut program = CompiledProgram::new(owner(ids));
    let target = resource(ids, program.owner.project, ResourceKind::Ui);
    program
        .bindings
        .insert(ids.generate(), CompiledBinding::Resource(target));
    program
        .variables
        .insert(ids.generate(), (ValueType::Int, Value::Int(0)));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    entry(ids, &mut program, graph, "begin");
    (Arc::new(program), target)
}

#[test]
fn exact_program_arc_shares_one_index_across_independent_instances() {
    let mut ids = SequenceIdGenerator::new(99_600_000);
    let (program, variable, _, _) = counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let a_record = &session.instances[&a.instance];
    let b_record = &session.instances[&b.instance];
    assert!(Arc::ptr_eq(&a_record.prepared, &b_record.prepared));
    assert!(Arc::ptr_eq(a_record.prepared.program(), &program));
    assert_eq!(session.prepared_programs.len(), 1);
    assert!(session.prepared_index_bytes >= a_record.prepared.index_bytes());
    assert!(session.prepared_index_bytes > 0);
    session.set_variable(a, variable, Value::Int(7)).unwrap();
    assert_eq!(session.variable(b, variable).unwrap(), Value::Int(0));
}

#[test]
fn same_author_ids_with_a_distinct_arc_and_version_have_distinct_indexes() {
    let mut ids = SequenceIdGenerator::new(99_610_000);
    let (program, variable, _, _) = debug_source_counter(&mut ids);
    let mut changed = program.clone();
    let payload = Arc::make_mut(&mut changed);
    payload.variables.get_mut(&variable).unwrap().1 = Value::Int(23);
    payload.definition_source.as_mut().unwrap().resource.version = ResourceVersion::Published {
        revision: ids.generate::<OwnerId>().into_raw(),
    };
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, changed);
    assert_eq!(
        session.instances[&a.instance].program.owner,
        session.instances[&b.instance].program.owner
    );
    assert!(!Arc::ptr_eq(
        &session.instances[&a.instance].prepared,
        &session.instances[&b.instance].prepared
    ));
    assert_ne!(
        session.debug_code_source(a).unwrap(),
        session.debug_code_source(b).unwrap()
    );
    assert_eq!(session.prepared_programs.len(), 2);
    assert_eq!(session.variable(a, variable).unwrap(), Value::Int(0));
    assert_eq!(session.variable(b, variable).unwrap(), Value::Int(23));
}

#[test]
fn index_budget_failure_publishes_neither_cache_nor_instance() {
    let mut ids = SequenceIdGenerator::new(99_620_000);
    let (program, _, _, _) = counter(&mut ids);
    let prepared = PreparedProgram::prepare(program.clone()).unwrap();
    assert!(prepared.index_bytes() > 0);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    session.limits.live_bytes = session.live_bytes() + prepared.index_bytes() - 1;
    let before = prepared_observation(&session);
    let error = session
        .register_instance(owner, program, Default::default(), &NullHost)
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(prepared_observation(&session), before);
}

#[test]
fn regular_registration_charges_the_complete_candidate_binding_values() {
    let mut ids = SequenceIdGenerator::new(99_630_000);
    let (program, target) = bound_program(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![target]).unwrap();
    let first_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let first = session
        .register_instance(first_owner, program.clone(), Default::default(), &NullHost)
        .unwrap();
    let variable_bytes = session.instances[&first.instance].variable_bytes;
    let binding_bytes = crate::events::value_bytes(&Value::Resource(target)).unwrap();
    assert!(binding_bytes > 0);
    let second_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    session.limits.live_bytes = session.live_bytes() + variable_bytes + binding_bytes - 1;
    let before = prepared_observation(&session);
    let error = session
        .register_instance(second_owner, program.clone(), Default::default(), &NullHost)
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(prepared_observation(&session), before);
    session.limits.live_bytes += 1;
    session
        .register_instance(second_owner, program, Default::default(), &NullHost)
        .unwrap();
    assert_eq!(session.live_bytes(), session.limits.live_bytes);
    assert_eq!(session.prepared_programs.len(), 1);
}

#[test]
fn binding_plan_registration_charges_complete_candidate_and_remains_atomic() {
    let mut ids = SequenceIdGenerator::new(99_640_000);
    let project = ids.generate::<OwnerId>().into_raw();
    let code = resource(&mut ids, project, ResourceKind::BlueprintLibrary);
    let a_source = resource(&mut ids, project, ResourceKind::Ui);
    let b_source = resource(&mut ids, project, ResourceKind::Ui);
    let bound = resource(&mut ids, project, ResourceKind::Ui);
    let source = DefinitionSourceKey {
        resource: code,
        definition: ids.generate(),
    };
    let binding = ids.generate();
    let mut program = CompiledProgram::new(SourceOwner {
        project,
        resource: code.resource,
        definition: source.definition,
    });
    program.definition_source = Some(source);
    program.required_bindings.insert(
        binding,
        CompiledBindingRequirement::Resource {
            resource_kind: ResourceKind::Ui,
        },
    );
    program
        .variables
        .insert(ids.generate(), (ValueType::Int, Value::Int(0)));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    entry(&mut ids, &mut program, graph, "begin");
    let program = Arc::new(program);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .freeze_resources(vec![code, a_source, b_source, bound])
        .unwrap();
    let mut make_plan = |endpoint_source: FrozenResourceRef| InstanceBindingPlan {
        endpoint_source,
        definition_source: source,
        binding_owner: BindingOwner {
            project,
            asset: endpoint_source.resource,
            slot: ids.generate(),
        },
        bindings: BTreeMap::from([(binding, ResolvedBinding::Resource(bound))]),
        variable_bindings: Default::default(),
        initial_values: Default::default(),
        imports: Default::default(),
    };
    let a_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let a = session
        .register_instance_plan(a_owner, program.clone(), make_plan(a_source), &NullHost)
        .unwrap();
    let second_storage =
        session.instances[&a.instance].variable_bytes + session.instances[&a.instance].plan_bytes;
    let binding_bytes = crate::events::value_bytes(&Value::Resource(bound)).unwrap();
    let b_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let b_plan = make_plan(b_source);
    session.limits.live_bytes = session.live_bytes() + second_storage + binding_bytes - 1;
    let before = prepared_observation(&session);
    let error = session
        .register_instance_plan(b_owner, program.clone(), b_plan.clone(), &NullHost)
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(prepared_observation(&session), before);
    session.limits.live_bytes += 1;
    session
        .register_instance_plan(b_owner, program, b_plan, &NullHost)
        .unwrap();
    assert_eq!(session.live_bytes(), session.limits.live_bytes);
    assert_eq!(session.prepared_programs.len(), 1);
}

#[test]
fn failed_override_discards_a_new_prepared_candidate() {
    let mut ids = SequenceIdGenerator::new(99_650_000);
    let (program, _, _, _) = counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let before = prepared_observation(&session);
    let overrides = BTreeMap::from([(ids.generate(), Value::Int(1))]);
    let error = session
        .register_instance(owner, program, overrides, &NullHost)
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::TypeMismatch);
    assert_eq!(prepared_observation(&session), before);
}

#[test]
fn inherited_policy_failure_discards_a_new_prepared_candidate() {
    let mut ids = SequenceIdGenerator::new(99_660_000);
    let (program, _, _, site) = debug_source_counter(&mut ids);
    let source = program.definition_source.unwrap();
    let mut policy = debug_source_policy(&program, &site);
    policy.breakpoints[0].node = Some(ids.generate());
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .set_debug_source_policies(vec![(source, policy)])
        .unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let before = prepared_observation(&session);
    let error = session
        .register_instance(owner, program, Default::default(), &NullHost)
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::InvalidHandle);
    assert_eq!(prepared_observation(&session), before);
}

#[test]
fn closing_one_shared_owner_retains_index_and_last_close_reclaims_it() {
    let mut ids = SequenceIdGenerator::new(99_670_000);
    let (program, _, _, _) = counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let a = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let b = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let weak = Arc::downgrade(&session.instances[&a.instance].prepared);
    let index_bytes = session.prepared_index_bytes;
    session.close_owner(a.owner, &mut host).unwrap();
    assert_eq!(session.prepared_programs.len(), 1);
    assert_eq!(session.prepared_index_bytes, index_bytes);
    assert!(weak.upgrade().is_some());
    session.close_owner(b.owner, &mut host).unwrap();
    assert_eq!(session.prepared_programs.len(), 0);
    assert_eq!(session.prepared_index_bytes, 0);
    assert!(weak.upgrade().is_none());
}

#[test]
fn retirement_cancels_waiting_vm_and_reclaims_its_last_shared_index() {
    let mut ids = SequenceIdGenerator::new(99_680_000);
    let (program, _, key) = delay_program(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let weak = Arc::downgrade(&session.instances[&handle.instance].prepared);
    session.start(handle, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().waiting, 1);
    session.destroy_owner(handle.owner, &mut host).unwrap();
    assert_eq!(session.observe().tasks, 0);
    assert_eq!(session.observe().waiting, 0);
    assert_eq!(session.prepared_programs.len(), 0);
    assert_eq!(session.prepared_index_bytes, 0);
    assert!(weak.upgrade().is_none());
}

#[test]
fn stop_reclaims_indexes_and_same_code_is_prepared_in_a_new_run() {
    let mut ids = SequenceIdGenerator::new(99_690_000);
    let (program, _, _, key) = counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program.clone());
    let weak = Arc::downgrade(&session.instances[&handle.instance].prepared);
    session.start(handle, key, Default::default()).unwrap();
    let old_run = session.run_id();
    session.stop(&mut host);
    assert_eq!(session.prepared_programs.len(), 0);
    assert_eq!(session.prepared_index_bytes, 0);
    assert!(weak.upgrade().is_none());
    let mut next = RunSession::new(Default::default(), Default::default()).unwrap();
    instance(&mut next, &mut host, OwnerKind::Ui, program);
    assert_ne!(next.run_id(), old_run);
    assert_eq!(next.prepared_programs.len(), 1);
    assert!(next.prepared_index_bytes > 0);
}

#[test]
fn repeated_invocations_reuse_indexes_without_accumulating_shared_charges() {
    let mut ids = SequenceIdGenerator::new(99_700_000);
    let (program, variable, _, key) = counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let before = prepared_observation(&session);
    let weak = Arc::downgrade(&session.instances[&handle.instance].prepared);
    for _ in 0..32 {
        session.start(handle, key, Default::default()).unwrap();
        drain(&mut session, &mut host);
        session.take_completed();
        assert_eq!(prepared_observation(&session), before);
        assert!(weak.upgrade().is_some());
    }
    assert_eq!(session.variable(handle, variable).unwrap(), Value::Int(32));
}

#[test]
fn indexed_debug_directory_queries_do_not_change_runtime_observations() {
    let mut ids = SequenceIdGenerator::new(99_710_000);
    let (program, _, _, _) = debug_source_counter(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let before = prepared_observation(&session);
    for _ in 0..16 {
        assert!(!session.debug_sites(handle).unwrap().is_empty());
        assert_eq!(prepared_observation(&session), before);
    }
}

fn empty_program(ids: &mut SequenceIdGenerator) -> (Arc<CompiledProgram>, EntryKey) {
    let mut program = CompiledProgram::new(owner(ids));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    let key = entry(ids, &mut program, graph, "begin");
    (Arc::new(program), key)
}

#[test]
fn empty_argument_and_local_frame_has_a_nonzero_private_reservation() {
    let mut ids = SequenceIdGenerator::new(99_720_000);
    let (program, key) = empty_program(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let index_bytes = session.prepared_index_bytes;
    let before = session.live_bytes();
    let task = session.start(handle, key, Default::default()).unwrap();
    let private = session.scheduler.tasks[&task].vm.retained_bytes();
    assert!(
        private > 0,
        "empty frames must not hide their private reservation"
    );
    assert!(session.live_bytes() >= before + private);
    assert_eq!(session.prepared_index_bytes, index_bytes);
    drain(&mut session, &mut host);
    session.take_completed();
    assert_eq!(session.live_bytes(), before);
}

#[test]
fn empty_private_vm_budget_failure_is_atomic_before_task_scheduling() {
    let mut ids = SequenceIdGenerator::new(99_730_000);
    let (program, key) = empty_program(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let vm = ProgramInvocation::new_prepared(
        session.instances[&handle.instance].prepared.clone(),
        key,
        InvocationScope {
            run: session.run_id(),
            owner: handle.owner,
            instance: handle,
            invocation: ids.generate(),
            task: ids.generate(),
        },
        Default::default(),
        session.execution_limits,
    )
    .unwrap();
    let private = vm.retained_bytes();
    assert!(private > 0);
    drop(vm);
    session.limits.live_bytes = session.live_bytes() + private - 1;
    let before = prepared_observation(&session);
    let error = session.start(handle, key, Default::default()).unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(prepared_observation(&session), before);
    assert_eq!(session.scheduler.ready_count(), 0);
    session.limits.live_bytes = RunLimits::default().live_bytes;
    session.start(handle, key, Default::default()).unwrap();
}

#[test]
fn private_constructor_quota_failure_is_budget_without_partial_task_or_cache() {
    let mut ids = SequenceIdGenerator::new(99_740_000);
    let (program, key) = empty_program(&mut ids);
    let mut session = RunSession::new(
        Default::default(),
        ExecutionLimits {
            retained_bytes: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let before = prepared_observation(&session);
    let error = session.start(handle, key, Default::default()).unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(error.message, "invocation private control budget exhausted");
    assert_eq!(prepared_observation(&session), before);
    assert_eq!(session.scheduler.ready_count(), 0);
    for message in [
        "invocation private control budget exhausted",
        "execution retained data budget exhausted",
        "execution value size budget exhausted",
    ] {
        let error = crate::instance::invocation_constructor_error(message.into());
        assert_eq!(error.kind, RuntimeErrorKind::Budget);
        assert_eq!(error.message, message);
    }
    for message in ["entry graph is missing", "unknown validation budget marker"] {
        let error = crate::instance::invocation_constructor_error(message.into());
        assert_eq!(error.kind, RuntimeErrorKind::Protocol);
        assert_eq!(error.message, message);
    }
}

#[test]
fn event_fanout_private_constructor_quota_failure_installs_no_partial_vm() {
    let mut ids = SequenceIdGenerator::new(99_750_000);
    let (program, variable, event, _) = counter(&mut ids);
    let mut session = RunSession::new(
        Default::default(),
        ExecutionLimits {
            retained_bytes: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let index_bytes = session.prepared_index_bytes;
    session.emit(handle, event, Default::default()).unwrap();
    let report = session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(report.faults, 1);
    assert_eq!(session.scheduler.tasks.len(), 0);
    assert_eq!(session.scheduler.ready_count(), 0);
    assert_eq!(session.prepared_programs.len(), 1);
    assert_eq!(session.prepared_index_bytes, index_bytes);
    assert_eq!(
        session.instances[&handle.instance].variables[&variable],
        Value::Int(0)
    );
    let observation = session.observe();
    assert_eq!(
        observation.diagnostics.last().unwrap().kind,
        RuntimeErrorKind::Budget
    );
    assert_eq!(
        observation.diagnostics.last().unwrap().message,
        "invocation private control budget exhausted"
    );
}

#[test]
fn real_waiting_cancel_retains_exact_scope_once_before_cleanup_and_retires_on_close() {
    let mut ids = SequenceIdGenerator::new(99_760_000);
    let (program, variable, key) = delay_program(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .set_debug_capture_policy(
            DebugCapturePolicy::editor(),
            DebugHistoryLimits {
                records: 1,
                bytes: 64 * 1024,
            },
        )
        .unwrap();
    let capture = session.debug_capture_policy();
    assert!(capture.capture_faults && capture.trace_events > 0 && capture.trace_bytes > 0);
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let before = session.live_bytes();
    let weak = Arc::downgrade(&session.instances[&handle.instance].prepared);
    let task = session.start(handle, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(session.observe().waiting, 1);
    let target = session
        .debug_targets(32)
        .unwrap()
        .into_iter()
        .find(|target| target.scope.task == task)
        .unwrap();
    let lease = session.debug_pause(target.task, 0).unwrap();
    let report = session
        .debug_control(&lease, DebugCommand::Cancel, &mut host)
        .unwrap();
    assert!(matches!(report.state, DebugTargetState::Cancelled));
    assert_eq!(session.observe().tasks, 0);
    assert_eq!(session.observe().waiting, 0);
    assert!(session.debug_targets(32).unwrap().is_empty());
    let history = session.debug_history(32).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].lease.scope, target.scope);
    assert!(matches!(history[0].state, DebugTargetState::Cancelled));
    assert_eq!(session.variable(handle, variable).unwrap(), Value::Int(0));
    assert_eq!(session.live_bytes(), before);
    let exact = history[0].lease.clone();
    session.retain_debug_task_cancellation(task);
    assert!(
        session
            .debug_control(&lease, DebugCommand::Cancel, &mut host)
            .is_err()
    );
    let retained = session.debug_history(32).unwrap();
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].lease, exact);
    session.close_owner(handle.owner, &mut host).unwrap();
    assert!(session.debug_history(32).unwrap().is_empty());
    assert!(weak.upgrade().is_none());
}

#[test]
fn cancelled_history_uses_the_existing_record_reservation_without_unbounded_growth() {
    let mut ids = SequenceIdGenerator::new(99_770_000);
    let (program, key) = empty_program(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .set_debug_capture_policy(
            DebugCapturePolicy::editor(),
            DebugHistoryLimits {
                records: 1,
                bytes: 64 * 1024,
            },
        )
        .unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let before = session.live_bytes();
    let mut previous = None;
    for _ in 0..8 {
        let task = session.start(handle, key, Default::default()).unwrap();
        let target = session
            .debug_targets(32)
            .unwrap()
            .into_iter()
            .find(|target| target.scope.task == task)
            .unwrap();
        let lease = session.debug_pause(target.task, 0).unwrap();
        session
            .debug_control(&lease, DebugCommand::Cancel, &mut host)
            .unwrap();
        let history = session.debug_history(32).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].lease.scope, target.scope);
        assert!(matches!(history[0].state, DebugTargetState::Cancelled));
        assert_ne!(previous, Some(history[0].lease.clone()));
        previous = Some(history[0].lease.clone());
        assert_eq!(session.live_bytes(), before);
        assert_eq!(session.observe().tasks, 0);
    }
    session.stop(&mut host);
    assert!(session.debug_history(32).unwrap().is_empty());
}

#[test]
fn cancellation_without_capture_does_not_create_history_or_keep_a_vm() {
    let mut ids = SequenceIdGenerator::new(99_780_000);
    let (program, key) = empty_program(&mut ids);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .set_debug_capture_policy(
            DebugCapturePolicy {
                trace_events: 0,
                trace_bytes: 0,
                capture_faults: false,
                ..DebugCapturePolicy::editor()
            },
            DebugHistoryLimits {
                records: 1,
                bytes: 64 * 1024,
            },
        )
        .unwrap();
    let mut host = NullHost;
    let handle = instance(&mut session, &mut host, OwnerKind::Ui, program);
    let before = session.live_bytes();
    let task = session.start(handle, key, Default::default()).unwrap();
    let target = session
        .debug_targets(32)
        .unwrap()
        .into_iter()
        .find(|target| target.scope.task == task)
        .unwrap();
    let lease = session.debug_pause(target.task, 0).unwrap();
    session
        .debug_control(&lease, DebugCommand::Cancel, &mut host)
        .unwrap();
    assert!(session.debug_history(32).unwrap().is_empty());
    assert_eq!(session.live_bytes(), before);
    assert_eq!(session.observe().tasks, 0);
}

#[test]
fn prepared_scratch_budget_classification_preserves_exact_core_errors() {
    let mut ids = SequenceIdGenerator::new(99_790_000);
    let (program, _) = empty_program(&mut ids);
    let message = PreparedProgram::prepare_with_budgets(program, MAX_PREPARED_INDEX_BYTES, 0)
        .err()
        .expect("zero scratch reservation cannot enter the validator");
    assert_eq!(message, "prepared validation scratch budget exhausted");
    let error = crate::instance::prepared_program_error(message.clone());
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(error.message, message);
    for message in [
        "entry graph is missing",
        "unknown validation scratch budget marker",
    ] {
        let error = crate::instance::prepared_program_error(message.into());
        assert_eq!(error.kind, RuntimeErrorKind::Protocol);
        assert_eq!(error.message, message);
    }
}
