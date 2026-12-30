use crate::*;
use blueprint::*;
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::{sync::Arc, time::Duration};

#[derive(Default)]
struct InspectionHost {
    calls: usize,
    fail: bool,
    installation: bool,
    pending: Option<DebugInstallIdentity>,
}
impl HostDispatcher for InspectionHost {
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
        self.calls += 1;
        if self.fail {
            return Err("inspection Host failure".into());
        }
        if self.installation {
            self.pending = Some(DebugInstallIdentity {
                scope: *scope,
                call: call.clone(),
                ticket: None,
            });
        }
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
}
struct Fixture {
    session: RunSession,
    host: InspectionHost,
    instance: InstanceHandle,
    key: EntryKey,
    variable: VariableId,
    event: EventId,
    pin: SourceLocation,
}
impl Fixture {
    fn new(capture: bool, variables: usize, limits: RunLimits) -> Self {
        let mut ids = SequenceIdGenerator::new(98_180_000);
        let source_owner = SourceOwner {
            project: ids.generate::<OwnerId>().into_raw(),
            resource: ids.generate::<OwnerId>().into_raw(),
            definition: ids.generate(),
        };
        let mut program = CompiledProgram::new(source_owner);
        let variable = ids.generate();
        program
            .variables
            .insert(variable, (ValueType::Int, Value::Int(0)));
        for _ in 1..variables {
            program
                .variables
                .insert(ids.generate(), (ValueType::Int, Value::Int(9)));
        }
        let spec = builtin_operation_specs()
            .into_iter()
            .find(|spec| spec.operation == HostOperation::RuntimeLog)
            .unwrap();
        program.required_specs.push(spec.clone());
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
                inputs: spec
                    .inputs
                    .iter()
                    .map(|port| (port.name.clone(), port.ty.clone()))
                    .collect(),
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
        let graph_id = ids.generate();
        let key = EntryKey::Task(ids.generate());
        program.graphs.insert(graph_id, Arc::new(graph));
        program.entries.insert(
            key,
            CompiledEntry {
                graph: graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        for name in ["begin", "one", "log", "set"] {
            let location = SourceLocation {
                owner: source_owner,
                graph: graph_id,
                node: Some(ids.generate()),
                pin: None,
                port: None,
            };
            program
                .sources
                .nodes
                .insert((graph_id, name.into()), location);
        }
        let mut pin = program.sources.nodes[&(graph_id, "log".into())].clone();
        pin.pin = Some(ids.generate());
        program
            .sources
            .pins
            .insert((graph_id, "log".into(), "value".into()), pin.clone());
        let event = ids.generate();
        program.event_schemas.insert(event, vec![]);
        program.handlers.push(CompiledHandler {
            event,
            entry: key,
            order: 0,
            host_event: "inspection.event".into(),
            target: None,
        });
        program.startup.push(key);
        let mut session = RunSession::new(limits, Default::default()).unwrap();
        if capture {
            session
                .set_debug_capture_policy(DebugCapturePolicy::editor(), Default::default())
                .unwrap();
        }
        let mut host = InspectionHost::default();
        let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
        let instance = session
            .register_instance(owner, Arc::new(program), Default::default(), &host)
            .unwrap();
        session.mount_owner(owner, &mut host).unwrap();
        Self {
            session,
            host,
            instance,
            key,
            variable,
            event,
            pin,
        }
    }
    fn start(&mut self) -> TaskId {
        self.session
            .start(self.instance, self.key, Default::default())
            .unwrap()
    }
    fn drain(&mut self) {
        for _ in 0..128 {
            self.session.tick(Duration::ZERO, &mut self.host).unwrap();
            if self.session.observe().tasks == 0 {
                return;
            }
        }
        panic!("fixture did not finish its real VM");
    }
    fn paused(&mut self) -> DebugTaskLease {
        self.session
            .set_debug_policy(
                self.instance,
                DebugPolicy {
                    stop_on_entry: true,
                    ..Default::default()
                },
            )
            .unwrap();
        self.start();
        self.session.tick(Duration::ZERO, &mut self.host).unwrap();
        self.session
            .debug_selection()
            .expect("real stop-on-entry pause")
    }
    fn fault(&mut self) -> DebugHistoryLease {
        self.host.fail = true;
        self.start();
        self.drain();
        let entries = self.session.debug_history(32).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(matches!(entries[0].state, DebugTargetState::Faulted));
        entries[0].lease
    }
}

#[test]
fn capture_disabled_preserves_default_budget_and_execution() {
    let mut fixture = Fixture::new(false, 1, Default::default());
    assert_eq!(
        fixture.session.debug_capture_policy(),
        DebugCapturePolicy::default()
    );
    assert_eq!(fixture.session.debug_bytes(), 0);
    let task = fixture.start();
    let trace = fixture.session.scheduler.tasks[&task]
        .vm
        .debug_trace(128, 32768)
        .unwrap();
    assert!(!trace.enabled);
    assert!(trace.events.is_empty());
    fixture.drain();
    assert_eq!(fixture.host.calls, 1);
    assert_eq!(
        fixture
            .session
            .variable(fixture.instance, fixture.variable)
            .unwrap(),
        Value::Int(1)
    );
    assert!(fixture.session.debug_history(32).unwrap().is_empty());
    assert_eq!(fixture.session.debug_bytes(), 0);
}

#[test]
fn capture_session_budget_preflight_does_not_install_any_vm_or_reservation() {
    let mut fixture = Fixture::new(false, 1, Default::default());
    fixture.start();
    fixture.start();
    let before = fixture
        .session
        .scheduler
        .tasks
        .values()
        .map(|task| task.vm.retained_bytes())
        .collect::<Vec<_>>();
    let generation = fixture.session.debug.generation;
    let epoch = fixture.session.query_epoch;
    fixture.session.limits.live_bytes = fixture.session.live_bytes();
    let error = fixture
        .session
        .set_debug_capture_policy(DebugCapturePolicy::editor(), Default::default())
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(
        fixture.session.debug_capture_policy(),
        DebugCapturePolicy::default()
    );
    assert_eq!(fixture.session.debug_bytes(), 0);
    assert_eq!(fixture.session.debug.generation, generation);
    assert_eq!(fixture.session.query_epoch, epoch);
    assert_eq!(
        before,
        fixture
            .session
            .scheduler
            .tasks
            .values()
            .map(|task| task.vm.retained_bytes())
            .collect::<Vec<_>>()
    );
    assert!(
        fixture.session.scheduler.tasks.values().all(|task| !task
            .vm
            .debug_trace(128, 32768)
            .unwrap()
            .enabled)
    );
}

#[test]
fn capture_vm_budget_preflight_is_atomic_even_when_later_vm_cannot_fit() {
    let mut fixture = Fixture::new(false, 1, Default::default());
    fixture.start();
    fixture.start();
    let last = *fixture.session.scheduler.tasks.keys().last().unwrap();
    let prepared = fixture.session.instances[&fixture.instance.instance]
        .prepared
        .clone();
    let task = fixture.session.scheduler.tasks.get_mut(&last).unwrap();
    let mut limits = ExecutionLimits {
        retained_bytes: 1024,
        ..ExecutionLimits::default()
    };
    let error = ProgramInvocation::new_prepared(
        prepared.clone(),
        fixture.key,
        task.scope,
        Default::default(),
        limits,
    )
    .err()
    .expect("the original absolute capacity is below private control minimum");
    assert_eq!(error, "invocation private control budget exhausted");
    let private_base = ProgramInvocation::new_prepared(
        prepared.clone(),
        fixture.key,
        task.scope,
        Default::default(),
        Default::default(),
    )
    .unwrap()
    .retained_bytes();
    // Preserve the original 1024-byte capture headroom, not an enlarged trace limit.
    limits.retained_bytes = private_base.checked_add(1024).unwrap();
    task.vm = ProgramInvocation::new_prepared(
        prepared,
        fixture.key,
        task.scope,
        Default::default(),
        limits,
    )
    .unwrap();
    let before = fixture
        .session
        .scheduler
        .tasks
        .values()
        .map(|task| task.vm.retained_bytes())
        .collect::<Vec<_>>();
    assert!(
        fixture
            .session
            .set_debug_capture_policy(DebugCapturePolicy::editor(), Default::default())
            .is_err()
    );
    assert_eq!(
        fixture.session.debug_capture_policy(),
        DebugCapturePolicy::default()
    );
    assert_eq!(
        before,
        fixture
            .session
            .scheduler
            .tasks
            .values()
            .map(|task| task.vm.retained_bytes())
            .collect::<Vec<_>>()
    );
    assert_eq!(fixture.session.debug_bytes(), 0);
}

#[test]
fn invalid_capture_before_any_owner_and_generation_overflow_are_atomic() {
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut policy = DebugCapturePolicy::editor();
    policy.trace_events = 0;
    assert!(
        session
            .set_debug_capture_policy(policy, Default::default())
            .is_err()
    );
    assert_eq!(
        session.debug_capture_policy(),
        DebugCapturePolicy::default()
    );
    assert_eq!(session.debug_bytes(), 0);
    session.debug.generation = u64::MAX;
    assert!(
        session
            .set_debug_capture_policy(DebugCapturePolicy::editor(), Default::default())
            .is_err()
    );
    assert_eq!(session.query_epoch, 0);
    assert_eq!(
        session.debug_capture_policy(),
        DebugCapturePolicy::default()
    );
}

#[test]
fn pin_watch_and_trace_reads_do_not_advance_or_call_host_and_reject_foreign_frames() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    let lease = fixture.paused();
    let snapshot = fixture
        .session
        .debug_frames(&lease, Default::default())
        .unwrap();
    let frame = DebugFrameLease {
        task: lease.clone(),
        frame: snapshot.frames[0].frame,
    };
    let before = fixture.session.scheduler.tasks[&lease.scope.task]
        .vm
        .steps_used();
    let trace = fixture.session.debug_trace(&lease, 128, 32768).unwrap();
    for _ in 0..8 {
        let watch = fixture
            .session
            .debug_watch(&frame, &fixture.pin, Default::default())
            .unwrap();
        assert_eq!(watch.state, DebugPinState::NotEvaluated);
        assert_eq!(watch.value, None);
        assert_eq!(
            fixture
                .session
                .debug_trace(&lease, 128, 32768)
                .unwrap()
                .total,
            trace.total
        );
    }
    assert_eq!(
        fixture.session.scheduler.tasks[&lease.scope.task]
            .vm
            .steps_used(),
        before
    );
    assert_eq!(fixture.host.calls, 0);
    let mut ids = SequenceIdGenerator::new(98_190_000);
    let foreign = DebugFrameLease {
        frame: ids.generate(),
        ..frame.clone()
    };
    assert!(
        fixture
            .session
            .debug_watch(&foreign, &fixture.pin, Default::default())
            .is_err()
    );
    let mut wrong_pin = fixture.pin.clone();
    wrong_pin.owner.resource = ids.generate::<OwnerId>().into_raw();
    assert!(
        fixture
            .session
            .debug_watch(&frame, &wrong_pin, Default::default())
            .is_err()
    );
    let mut foreign_run = frame.clone();
    foreign_run.task.scope.run = ids.generate();
    assert!(
        fixture
            .session
            .debug_watch(&foreign_run, &fixture.pin, Default::default())
            .is_err()
    );
    fixture.session.clear_debug_trace(&lease).unwrap();
    assert!(
        fixture
            .session
            .debug_watch(&frame, &fixture.pin, Default::default())
            .is_err()
    );
    assert!(fixture.session.debug_trace(&lease, 128, 32768).is_err());
    let fresh = fixture.session.debug_selection().unwrap();
    assert!(fresh.query_epoch > lease.query_epoch);
    assert_eq!(
        fixture
            .session
            .debug_trace(&fresh, 128, 32768)
            .unwrap()
            .total,
        trace.total
    );
    assert_eq!(
        fixture.session.scheduler.tasks[&lease.scope.task]
            .vm
            .steps_used(),
        before
    );
}

#[test]
fn trace_completion_fifo_retains_exact_scope_after_scheduler_removal() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    fixture
        .session
        .set_debug_capture_policy(
            DebugCapturePolicy::editor(),
            DebugHistoryLimits {
                records: 2,
                bytes: 128 * 1024,
            },
        )
        .unwrap();
    let first_task = fixture.start();
    fixture.drain();
    let first = fixture.session.debug_history(2).unwrap()[0].lease;
    let second_task = fixture.start();
    fixture.drain();
    let third_task = fixture.start();
    fixture.drain();
    let history = fixture.session.debug_history(2).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].lease.scope.task, second_task);
    assert_eq!(history[1].lease.scope.task, third_task);
    assert_ne!(first_task, third_task);
    assert!(
        history
            .iter()
            .all(|entry| matches!(entry.state, DebugTargetState::Completed))
    );
    assert!(fixture.session.debug_history(1).is_err());
    assert!(
        fixture
            .session
            .debug_history_trace(&first, 128, 32768)
            .is_err()
    );
    let lease = history[1].lease;
    let before = fixture
        .session
        .debug_history_trace(&lease, 128, 32768)
        .unwrap();
    assert!(before.enabled);
    assert!(!before.events.is_empty());
    fixture.session.take_completed();
    assert!(fixture.session.scheduler.tasks.is_empty());
    let after = fixture
        .session
        .debug_history_trace(&lease, 128, 32768)
        .unwrap();
    assert_eq!(after.total, before.total);
    assert_eq!(after.events.len(), before.events.len());
    assert_eq!(fixture.host.calls, 3);
    let forged = DebugHistoryLease {
        generation: lease.generation + 1,
        ..lease
    };
    assert!(
        fixture
            .session
            .debug_history_trace(&forged, 128, 32768)
            .is_err()
    );
    let mut foreign = lease;
    foreign.scope.run = cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
    assert!(
        fixture
            .session
            .debug_history_trace(&foreign, 128, 32768)
            .is_err()
    );
    fixture
        .session
        .close_owner(fixture.instance.owner, &mut fixture.host)
        .unwrap();
    assert!(fixture.session.debug_history(2).unwrap().is_empty());
    assert!(
        fixture
            .session
            .debug_history_trace(&lease, 128, 32768)
            .is_err()
    );
}

#[test]
fn normal_fault_snapshot_and_instance_variables_are_immutable_after_task_removal() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    let lease = fixture.fault();
    let before = fixture
        .session
        .debug_history_fault(&lease, Default::default())
        .unwrap();
    assert!(!before.frames.is_empty());
    assert!(before.source.is_some());
    assert!(before.message.contains("inspection Host failure"));
    let variables = fixture
        .session
        .debug_history_variables(&lease, 0, 64, 16384)
        .unwrap();
    assert_eq!(variables.total, 1);
    assert!(!variables.truncated);
    assert_eq!(variables.values[0].id, fixture.variable);
    assert_eq!(variables.values[0].value, Some(Value::Int(0)));
    fixture
        .session
        .set_variable(fixture.instance, fixture.variable, Value::Int(7))
        .unwrap();
    let after = fixture
        .session
        .debug_history_fault(&lease, Default::default())
        .unwrap();
    assert_eq!(after.message, before.message);
    assert_eq!(after.steps_used, before.steps_used);
    assert_eq!(after.frames[0].frame, before.frames[0].frame);
    assert_eq!(
        fixture
            .session
            .debug_history_variables(&lease, 0, 64, 16384)
            .unwrap()
            .values[0]
            .value,
        Some(Value::Int(0))
    );
    assert_eq!(
        fixture
            .session
            .variable(fixture.instance, fixture.variable)
            .unwrap(),
        Value::Int(7)
    );
    assert_eq!(fixture.host.calls, 1);
    assert!(fixture.session.scheduler.tasks.is_empty());
    fixture.session.stop(&mut fixture.host);
    assert!(
        fixture
            .session
            .debug_history_fault(&lease, Default::default())
            .is_err()
    );
    assert!(
        fixture
            .session
            .debug_history_variables(&lease, 0, 64, 16384)
            .is_err()
    );
    assert_eq!(fixture.session.debug.inspection.reserved_bytes, 0);
}

#[test]
fn instance_fault_threshold_keeps_history_readable_until_owner_retirement() {
    let limits = RunLimits {
        instance_faults: 1,
        ..Default::default()
    };
    let mut fixture = Fixture::new(true, 1, limits);
    let lease = fixture.fault();
    assert!(fixture.session.instance(fixture.instance).is_err());
    assert_eq!(fixture.session.observe().faulted_instances, 1);
    assert!(
        !fixture
            .session
            .debug_history_fault(&lease, Default::default())
            .unwrap()
            .frames
            .is_empty()
    );
    assert_eq!(
        fixture
            .session
            .debug_history_variables(&lease, 0, 64, 16384)
            .unwrap()
            .values[0]
            .value,
        Some(Value::Int(0))
    );
    fixture
        .session
        .destroy_owner(fixture.instance.owner, &mut fixture.host)
        .unwrap();
    assert!(
        fixture
            .session
            .debug_history_fault(&lease, Default::default())
            .is_err()
    );
}

#[test]
fn host_install_failure_captures_before_cancel_and_cannot_replay_effect() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    fixture.host.installation = true;
    let task = fixture.start();
    fixture
        .session
        .tick(Duration::ZERO, &mut fixture.host)
        .unwrap();
    let scope = fixture.session.scheduler.tasks[&task].scope;
    assert_eq!(fixture.host.calls, 1);
    fixture
        .session
        .report_host_install_failure(scope, "candidate installation rejected".into())
        .unwrap();
    assert!(!fixture.session.scheduler.tasks.contains_key(&task));
    let lease = fixture.session.debug_history(32).unwrap()[0].lease;
    let snapshot = fixture
        .session
        .debug_history_fault(&lease, Default::default())
        .unwrap();
    assert_eq!(snapshot.scope, scope);
    assert!(!snapshot.frames.is_empty());
    assert!(snapshot.source.is_some());
    assert!(snapshot.message.contains("candidate installation rejected"));
    assert!(
        fixture
            .session
            .report_host_install_failure(scope, "duplicate".into())
            .is_err()
    );
    fixture.host.pending = None;
    fixture
        .session
        .tick(Duration::ZERO, &mut fixture.host)
        .unwrap();
    assert_eq!(fixture.host.calls, 1);
    assert_eq!(
        fixture
            .session
            .variable(fixture.instance, fixture.variable)
            .unwrap(),
        Value::Int(0)
    );
}

#[test]
fn selected_debug_advance_fault_keeps_context_before_terminal_return() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    fixture.host.fail = true;
    fixture.paused();
    let mut finished = false;
    for _ in 0..64 {
        let lease = fixture.session.debug_selection().unwrap();
        let report = if lease.core_pause_generation.is_some() {
            fixture
                .session
                .debug_control(&lease, DebugCommand::StepInto, &mut fixture.host)
                .unwrap()
        } else {
            fixture
                .session
                .debug_advance(&lease, &mut fixture.host)
                .unwrap()
        };
        if matches!(report.state, DebugTargetState::Faulted) {
            assert!(report.lease.is_none());
            finished = true;
            break;
        }
    }
    assert!(finished);
    assert_eq!(fixture.session.observe().state, RunState::Paused);
    let lease = fixture.session.debug_history(32).unwrap()[0].lease;
    assert!(
        !fixture
            .session
            .debug_history_fault(&lease, Default::default())
            .unwrap()
            .frames
            .is_empty()
    );
    assert!(
        !fixture
            .session
            .debug_history_trace(&lease, 128, 32768)
            .unwrap()
            .events
            .is_empty()
    );
    assert_eq!(fixture.host.calls, 1);
}

#[test]
fn selected_install_panic_retains_fault_and_never_replays_the_accepted_command() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    fixture.host.installation = true;
    fixture.paused();
    let mut permit = None;
    for _ in 0..64 {
        let lease = fixture.session.debug_selection().unwrap();
        let report = if lease.core_pause_generation.is_some() {
            fixture
                .session
                .debug_control(&lease, DebugCommand::StepInto, &mut fixture.host)
                .unwrap()
        } else {
            fixture
                .session
                .debug_advance(&lease, &mut fixture.host)
                .unwrap()
        };
        if report.install.is_some() {
            permit = report.install;
            break;
        }
    }
    let permit = permit.expect("accepted command installation permit");
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = fixture
            .session
            .with_debug_install::<()>(permit, |_| panic!("test installation panic"));
    }));
    assert!(panic.is_err());
    let lease = fixture.session.debug_history(32).unwrap()[0].lease;
    let fault = fixture
        .session
        .debug_history_fault(&lease, Default::default())
        .unwrap();
    assert!(fault.message.contains("panicked"));
    assert!(!fault.frames.is_empty());
    assert_eq!(fixture.host.calls, 1);
    fixture.host.pending = None;
    fixture.session.resume().unwrap();
    fixture
        .session
        .tick(Duration::ZERO, &mut fixture.host)
        .unwrap();
    assert_eq!(fixture.host.calls, 1);
    assert_eq!(
        fixture
            .session
            .variable(fixture.instance, fixture.variable)
            .unwrap(),
        Value::Int(0)
    );
}

#[test]
fn allocation_fault_uses_prepaid_history_before_scheduler_cancel_clears_frames() {
    let limits = RunLimits {
        allocation_bytes_per_tick: 1,
        frame_steps: 2,
        owner_slice_steps: 2,
        ..Default::default()
    };
    let mut fixture = Fixture::new(true, 1, limits);
    let reserved = fixture.session.debug.inspection.reserved_bytes;
    fixture.start();
    fixture.drain();
    let history = fixture.session.debug_history(32).unwrap();
    assert_eq!(history.len(), 1);
    assert!(matches!(history[0].state, DebugTargetState::Faulted));
    let fault = fixture
        .session
        .debug_history_fault(&history[0].lease, Default::default())
        .unwrap();
    assert!(!fault.frames.is_empty());
    assert!(fault.source.is_some());
    assert_eq!(fixture.session.debug.inspection.reserved_bytes, reserved);
    assert!(fixture.session.live_bytes() <= fixture.session.limits.live_bytes);
}

#[test]
fn fault_variable_and_frame_rows_share_policy_count_and_bytes_with_explicit_truncation() {
    let mut fixture = Fixture::new(true, 100, Default::default());
    let mut policy = DebugCapturePolicy::editor();
    policy.trace_events = 0;
    policy.trace_bytes = 0;
    policy.fault_limits = DebugSnapshotLimits {
        frames: 2,
        values: 8,
        bytes: 8192,
    };
    fixture
        .session
        .set_debug_capture_policy(policy, Default::default())
        .unwrap();
    let lease = fixture.fault();
    let variables = fixture
        .session
        .debug_history_variables(&lease, 0, 64, 16384)
        .unwrap();
    assert_eq!(variables.total, 100);
    assert!(variables.truncated);
    assert!(variables.values.len() <= 4);
    assert!(variables.bytes <= 16384);
    let fault = fixture
        .session
        .debug_history_fault(&lease, Default::default())
        .unwrap();
    assert!(fault.truncated);
    let rows = fault
        .frames
        .iter()
        .map(|frame| {
            frame.arguments.len()
                + frame.locals.len()
                + frame.outputs.len()
                + frame.temporaries.len()
        })
        .sum::<usize>()
        + fault.pins.len();
    assert!(rows + variables.values.len() <= policy.fault_limits.values);
    assert!(
        fixture
            .session
            .debug_history_trace(&lease, 128, 32768)
            .is_err()
    );
    let page = fixture
        .session
        .debug_history_variables(&lease, 0, 1, 16384)
        .unwrap();
    assert_eq!(page.values.len(), 1);
    assert_eq!(page.next_offset, Some(1));
    assert!(
        fixture
            .session
            .debug_history_variables(&lease, 0, 1, 1)
            .is_err()
    );
}

#[test]
fn startup_and_event_handler_vms_inherit_capture_without_instance_override() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    fixture.session.start_startup(fixture.instance).unwrap();
    fixture.drain();
    fixture
        .session
        .emit(fixture.instance, fixture.event, Default::default())
        .unwrap();
    fixture.drain();
    let history = fixture.session.debug_history(32).unwrap();
    assert_eq!(history.len(), 2);
    for entry in history {
        assert!(
            fixture
                .session
                .debug_history_trace(&entry.lease, 128, 32768)
                .unwrap()
                .enabled
        );
    }
    assert!(fixture.session.debug.policies.is_empty());
    assert_eq!(fixture.host.calls, 2);
}

#[test]
fn turning_off_trace_preserves_immutable_history_and_future_fault_capture() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    fixture.start();
    fixture.drain();
    let old = fixture.session.debug_history(32).unwrap()[0].lease;
    let old_total = fixture
        .session
        .debug_history_trace(&old, 128, 32768)
        .unwrap()
        .total;
    let mut policy = fixture.session.debug_capture_policy();
    policy.trace_events = 0;
    policy.trace_bytes = 0;
    fixture
        .session
        .set_debug_capture_policy(policy, Default::default())
        .unwrap();
    fixture.host.fail = true;
    fixture.start();
    fixture.drain();
    let history = fixture.session.debug_history(32).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(
        fixture
            .session
            .debug_history_trace(&old, 128, 32768)
            .unwrap()
            .total,
        old_total
    );
    assert!(
        !fixture
            .session
            .debug_history_fault(&history[1].lease, Default::default())
            .unwrap()
            .frames
            .is_empty()
    );
    assert!(
        fixture
            .session
            .debug_history_trace(&history[1].lease, 128, 32768)
            .is_err()
    );
}

#[test]
fn small_history_byte_capacity_evicts_fifo_and_bounded_queries_never_execute() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    fixture
        .session
        .set_debug_capture_policy(
            DebugCapturePolicy::editor(),
            DebugHistoryLimits {
                records: 32,
                bytes: 8192,
            },
        )
        .unwrap();
    fixture.start();
    fixture.drain();
    let first = fixture.session.debug_history(32).unwrap()[0].lease;
    for _ in 0..8 {
        fixture.start();
        fixture.drain();
    }
    let history = fixture.session.debug_history(32).unwrap();
    assert!(!history.is_empty());
    assert!(history.len() < 9);
    assert!(
        fixture
            .session
            .debug_history_trace(&first, 128, 32768)
            .is_err()
    );
    assert_eq!(fixture.session.debug.inspection.reserved_bytes, 8192);
    assert!(fixture.session.live_bytes() <= fixture.session.limits.live_bytes);
    let last = history.last().unwrap().lease;
    let one = fixture.session.debug_history_trace(&last, 1, 4096).unwrap();
    assert!(one.events.len() <= 1);
    assert!(one.truncated);
    assert!(fixture.session.debug_history_trace(&last, 1, 1).is_err());
    assert_eq!(fixture.host.calls, 9);
}

#[test]
fn reducing_history_record_capacity_retires_only_evicted_history_leases() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    for _ in 0..3 {
        fixture.start();
        fixture.drain();
    }
    let before = fixture.session.debug_history(32).unwrap();
    let last = before[2].lease;
    let total = fixture
        .session
        .debug_history_trace(&last, 128, 32768)
        .unwrap()
        .total;
    fixture
        .session
        .set_debug_capture_policy(
            DebugCapturePolicy::editor(),
            DebugHistoryLimits {
                records: 1,
                bytes: 65536,
            },
        )
        .unwrap();
    let after = fixture.session.debug_history(1).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].lease, last);
    assert_eq!(
        fixture
            .session
            .debug_history_trace(&last, 128, 32768)
            .unwrap()
            .total,
        total
    );
    assert!(
        fixture
            .session
            .debug_history_trace(&before[0].lease, 128, 32768)
            .is_err()
    );
    assert!(
        fixture
            .session
            .debug_history_trace(&before[1].lease, 128, 32768)
            .is_err()
    );
}

#[test]
fn clear_trace_epoch_failure_leaves_capture_and_progress_unchanged() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    fixture.paused();
    fixture.session.query_epoch = u64::MAX;
    let lease = fixture.session.debug_selection().unwrap();
    let trace = fixture.session.debug_trace(&lease, 128, 32768).unwrap();
    let steps = fixture.session.scheduler.tasks[&lease.scope.task]
        .vm
        .steps_used();
    assert!(fixture.session.clear_debug_trace(&lease).is_err());
    let after = fixture.session.debug_trace(&lease, 128, 32768).unwrap();
    assert_eq!(after.total, trace.total);
    assert_eq!(after.dropped, trace.dropped);
    assert_eq!(after.events.len(), trace.events.len());
    assert_eq!(
        fixture.session.scheduler.tasks[&lease.scope.task]
            .vm
            .steps_used(),
        steps
    );
    assert_eq!(fixture.host.calls, 0);
}

#[test]
fn faulted_run_keeps_other_owner_history_readable_but_refuses_execution_and_control() {
    let mut fixture = Fixture::new(true, 1, Default::default());
    let lease = fixture.fault();
    let before = fixture
        .session
        .debug_history_fault(&lease, Default::default())
        .unwrap();
    let total = fixture
        .session
        .debug_history_trace(&lease, 128, 32768)
        .unwrap()
        .total;
    let retiring = fixture.session.create_owner(OwnerKind::Ui, None).unwrap();
    fixture
        .session
        .mount_owner(retiring, &mut fixture.host)
        .unwrap();
    // Exercise the actual session Faulted path: epoch exhaustion while a different
    // subtree retires must not retire this snapshot's still-live identity.
    fixture.session.query_epoch = u64::MAX;
    fixture
        .session
        .destroy_owner(retiring, &mut fixture.host)
        .unwrap();
    assert_eq!(fixture.session.observe().state, RunState::Faulted);
    assert!(
        fixture
            .session
            .owners
            .records
            .contains_key(&fixture.instance.owner.owner)
    );
    assert!(!fixture.session.owners.records.contains_key(&retiring.owner));
    let directory = fixture.session.debug_history(32).unwrap();
    assert_eq!(directory.len(), 1);
    assert_eq!(directory[0].lease, lease);
    let after = fixture
        .session
        .debug_history_fault(&lease, Default::default())
        .unwrap();
    assert_eq!(after.message, before.message);
    assert_eq!(after.steps_used, before.steps_used);
    assert_eq!(after.frames[0].frame, before.frames[0].frame);
    assert_eq!(
        fixture
            .session
            .debug_history_trace(&lease, 128, 32768)
            .unwrap()
            .total,
        total
    );
    assert_eq!(
        fixture
            .session
            .debug_history_variables(&lease, 0, 64, 16384)
            .unwrap()
            .values[0]
            .value,
        Some(Value::Int(0))
    );
    assert!(
        fixture
            .session
            .start(fixture.instance, fixture.key, Default::default())
            .is_err()
    );
    assert!(
        fixture
            .session
            .tick(Duration::ZERO, &mut fixture.host)
            .is_err()
    );
    assert!(fixture.session.pause().is_err());
    assert!(fixture.session.resume().is_err());
    assert!(
        fixture
            .session
            .debug_pause(
                TaskHandle {
                    instance: fixture.instance,
                    task: lease.scope.task,
                    generation: 1
                },
                1
            )
            .is_err()
    );
    let control = DebugTaskLease {
        task: TaskHandle {
            instance: fixture.instance,
            task: lease.scope.task,
            generation: 1,
        },
        scope: lease.scope,
        pause_generation: fixture.session.debug.generation,
        query_epoch: fixture.session.query_epoch,
        host_generation: 0,
        core_pause_generation: None,
    };
    assert!(
        fixture
            .session
            .debug_control(&control, DebugCommand::Continue, &mut fixture.host)
            .is_err()
    );
    assert_eq!(fixture.host.calls, 1);
    let other_run = RunSession::new(Default::default(), Default::default()).unwrap();
    assert!(
        other_run
            .debug_history_fault(&lease, Default::default())
            .is_err()
    );
    fixture.session.stop(&mut fixture.host);
    assert_eq!(fixture.session.observe().state, RunState::Stopped);
    assert!(
        fixture
            .session
            .debug_history_fault(&lease, Default::default())
            .is_err()
    );
}

#[test]
fn execution_limit_pause_is_opt_in_and_resume_never_replays_the_fault() {
    for pause in [false, true] {
        let mut fixture = Fixture::new(true, 1, Default::default());
        fixture.session.execution_limits.steps = 1;
        if pause {
            fixture.session.set_pause_on_execution_limit(true);
        }
        let task = fixture.start();
        fixture.drain();
        assert_eq!(fixture.session.state() == RunState::Paused, pause);
        let history = fixture.session.debug_history(1).unwrap();
        assert_eq!(history[0].lease.scope.task, task);
        assert_eq!(
            history[0].fault_message.as_deref(),
            Some("execution step budget exhausted")
        );
        if pause {
            assert!(fixture.session.debug_selection().is_none());
            fixture.session.resume().unwrap();
            fixture.drain();
            assert_eq!(
                fixture.session.debug_history(1).unwrap()[0].lease,
                history[0].lease
            );
            assert_eq!(fixture.session.observe().tasks, 0);
        }
    }
}

#[test]
fn mid_run_debug_policy_and_capture_attach_succeed_on_live_fast_vm_task() {
    // 关闭初始 capture，使任务直接在 FastVm 高速轨上启动并步进至 Yielded。
    let mut fixture = Fixture::new(
        false,
        1,
        RunLimits {
            frame_steps: 1,
            owner_slice_steps: 1,
            ..Default::default()
        },
    );
    let _task = fixture.start();
    fixture
        .session
        .tick(Duration::ZERO, &mut fixture.host)
        .unwrap();
    assert_eq!(fixture.session.observe().tasks, 1);

    // 在 FastVm 已经步进后动态下发断点策略与轨迹捕获策略，验证绝不 panic 且成功命中断点。
    let log_site = fixture
        .session
        .debug_sites(fixture.instance)
        .unwrap()
        .into_iter()
        .find(|site| site.runtime_node == "log")
        .expect("log site must exist")
        .source;
    fixture
        .session
        .set_debug_policy(
            fixture.instance,
            DebugPolicy {
                breakpoints: vec![log_site],
                granularity: DebugGranularity::Node,
                ..Default::default()
            },
        )
        .unwrap();
    fixture
        .session
        .set_debug_capture_policy(DebugCapturePolicy::editor(), Default::default())
        .unwrap();

    // 放宽单帧步数并推进直到命中动态附加的断点。
    fixture.session.limits.frame_steps = 100;
    fixture.session.limits.owner_slice_steps = 100;
    for _ in 0..16 {
        if fixture.session.state() == RunState::Paused {
            break;
        }
        fixture
            .session
            .tick(Duration::ZERO, &mut fixture.host)
            .unwrap();
    }
    assert_eq!(fixture.session.state(), RunState::Paused);
    let lease = fixture
        .session
        .debug_selection()
        .expect("dynamic breakpoint on live FastVm must pause and select task");
    let snap = fixture
        .session
        .debug_frames(&lease, Default::default())
        .unwrap();
    assert_eq!(snap.pause.reason, DebugPauseReason::Breakpoint);
    assert_eq!(snap.pause.cursor.runtime_node, "log");
    assert_eq!(snap.frames.len(), 1);
    assert_eq!(fixture.host.calls, 0);

    // 继续执行直至完成，确认宿主调用只执行一次且终端轨迹已留存。
    fixture
        .session
        .debug_control(&lease, DebugCommand::Continue, &mut fixture.host)
        .unwrap();
    fixture.drain();
    assert_eq!(fixture.host.calls, 1);
    assert_eq!(fixture.session.observe().tasks, 0);
    let history = fixture.session.debug_history(1).unwrap();
    assert_eq!(history.len(), 1);
}
