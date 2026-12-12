use crate::{bridge::RuntimeHost, events::QueuedEvent, session::validate_program_arguments, *};
use blueprint::*;
use blueprint_definition::EventId;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::Duration,
};

pub(crate) struct RuntimeTask {
    pub vm: ProgramInvocation,
    pub scope: InvocationScope,
}
struct PreparedEvent {
    event: QueuedEvent,
    prepared: Vec<(TaskId, RuntimeTask)>,
    waiters: Vec<(u64, TaskId)>,
    bytes: usize,
}
pub(crate) struct ReadyWork {
    pub task: TaskId,
    pub resume: Option<ResumePayload>,
}
pub(crate) struct Waiter {
    pub task: TaskId,
    pub target: InstanceHandle,
    pub event: EventId,
    pub barrier: u64,
    pub order: u64,
}
#[derive(Clone, Debug)]
pub struct TaskCompletion {
    pub scope: InvocationScope,
    pub values: NamedValues,
}
/// Bounded observation history with immutable, already-measured payloads.
/// Keep mutations here so budget queries never revisit every old result.
#[derive(Default)]
pub(crate) struct CompletedTaskQueue {
    entries: VecDeque<(TaskCompletion, usize)>,
    payload_bytes: usize,
}
impl CompletedTaskQueue {
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub(crate) fn payload_bytes(&self) -> usize {
        self.payload_bytes
    }
    pub(crate) fn push_back(&mut self, completion: TaskCompletion, payload_bytes: usize) {
        self.payload_bytes = self.payload_bytes.saturating_add(payload_bytes);
        self.entries.push_back((completion, payload_bytes));
    }
    pub(crate) fn pop_front(&mut self) -> Option<TaskCompletion> {
        let (completion, bytes) = self.entries.pop_front()?;
        if self.payload_bytes == usize::MAX {
            // Saturating addition loses overflow information. Subtracting from
            // MAX could undercharge the remaining entries; recover from their
            // stored costs only on this exceptional mutation, never on a read.
            self.refresh_payload_bytes();
        } else {
            self.payload_bytes -= bytes;
        }
        Some(completion)
    }
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&TaskCompletion) -> bool) {
        self.entries.retain(|(completion, _)| keep(completion));
        self.refresh_payload_bytes();
    }
    fn refresh_payload_bytes(&mut self) {
        self.payload_bytes = self
            .entries
            .iter()
            .map(|(_, bytes)| *bytes)
            .fold(0usize, usize::saturating_add);
    }
    pub(crate) fn take(&mut self) -> Vec<TaskCompletion> {
        self.payload_bytes = 0;
        self.entries
            .drain(..)
            .map(|(completion, _)| completion)
            .collect()
    }
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.payload_bytes = 0;
    }
    #[cfg(test)]
    pub(crate) fn back(&self) -> Option<&TaskCompletion> {
        self.entries.back().map(|(completion, _)| completion)
    }
    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &TaskCompletion> {
        self.entries.iter().map(|(completion, _)| completion)
    }
}
/// The actual normalized result accepted into the original completion FIFO.
/// This is admission, not a claim that the VM has resumed or completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibraryTaskCompletionOutcome {
    pub error_kind: Option<LibraryCallErrorKind>,
}
#[derive(Default)]
pub(crate) struct Scheduler {
    pub tasks: BTreeMap<TaskId, RuntimeTask>,
    pub ready: BTreeMap<OwnerId, VecDeque<ReadyWork>>,
    pub active: BTreeMap<OwnerId, TaskId>,
    pub fair: VecDeque<OwnerId>,
    pub scheduled: BTreeSet<OwnerId>,
    pub waiters: Vec<Waiter>,
    pub timers: BTreeMap<(Duration, u64), TaskId>,
    pub host_tickets: BTreeMap<HostTaskHandle, TaskId>,
    pub order: u64,
    pub completed: CompletedTaskQueue,
}
impl Scheduler {
    pub fn ready_count(&self) -> usize {
        self.ready.values().map(VecDeque::len).sum()
    }
    pub fn mark_ready(&mut self, owner: OwnerId) {
        if self.scheduled.insert(owner) {
            self.fair.push_back(owner);
        }
    }
    pub fn enqueue(&mut self, owner: OwnerId, work: ReadyWork) {
        self.ready.entry(owner).or_default().push_back(work);
        self.mark_ready(owner);
    }
    pub fn next_order(&mut self) -> RuntimeResult<u64> {
        self.order = self.order.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "scheduler sequence exhausted")
        })?;
        Ok(self.order)
    }
}
impl RunSession {
    pub fn start(
        &mut self,
        instance: InstanceHandle,
        entry: EntryKey,
        arguments: NamedValues,
    ) -> RuntimeResult<TaskId> {
        self.ensure_open()?;
        let record = self.instance(instance)?;
        if self.owners.get(self.run, instance.owner)?.state != OwnerState::Ready {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "owner must be mounted before invocation",
            ));
        }
        let definition = record.program.entries.get(&entry).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::UnknownEntry,
                "entry is not in the frozen program",
            )
        })?;
        validate_program_arguments(
            &record.program,
            &definition.inputs,
            &arguments,
            self.value_limits(),
        )?;
        self.validate_values_for_owner(instance.owner, arguments.values())?;
        if self.total_task_count() >= self.limits.tasks
            || self.scheduler.ready_count() >= self.limits.ready_items
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "task/ready capacity exceeded",
            ));
        }
        let arguments = self.admit_named_values(instance, arguments)?;
        let record = self.instance(instance)?;
        let task = SystemIdGenerator.generate();
        let scope = InvocationScope {
            run: self.run,
            owner: instance.owner,
            instance,
            invocation: SystemIdGenerator.generate(),
            task,
        };
        let mut vm = ProgramInvocation::new_prepared(
            record.prepared.clone(),
            entry,
            scope,
            arguments,
            self.execution_limits,
        )
        .map_err(crate::instance::invocation_constructor_error)?;
        self.configure_task_debug(instance, &mut vm)?;
        if self
            .live_bytes()
            .checked_add(vm.retained_bytes())
            .is_none_or(|n| n > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "invocation allocation exceeds session capacity",
            ));
        }
        self.scheduler.tasks.insert(task, RuntimeTask { vm, scope });
        self.scheduler
            .enqueue(instance.owner.owner, ReadyWork { task, resume: None });
        Ok(task)
    }
    pub fn start_startup(&mut self, instance: InstanceHandle) -> RuntimeResult<Vec<TaskId>> {
        let entries = self.instance(instance)?.program.startup.clone();
        if self
            .total_task_count()
            .checked_add(entries.len())
            .is_none_or(|n| n > self.limits.tasks)
            || self
                .scheduler
                .ready_count()
                .checked_add(entries.len())
                .is_none_or(|n| n > self.limits.ready_items)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "startup fanout exceeds capacity",
            ));
        }
        let mut tasks = Vec::new();
        for entry in entries {
            match self.start(instance, entry, Default::default()) {
                Ok(task) => tasks.push(task),
                Err(error) => {
                    for task in &tasks {
                        self.scheduler.tasks.remove(task);
                    }
                    if let Some(queue) = self.scheduler.ready.get_mut(&instance.owner.owner) {
                        queue.retain(|work| !tasks.contains(&work.task));
                    }
                    if self
                        .scheduler
                        .ready
                        .get(&instance.owner.owner)
                        .is_none_or(|queue| queue.is_empty())
                        && !self.scheduler.active.contains_key(&instance.owner.owner)
                    {
                        self.scheduler
                            .fair
                            .retain(|owner| *owner != instance.owner.owner);
                        self.scheduler.scheduled.remove(&instance.owner.owner);
                    }
                    return Err(error);
                }
            }
        }
        Ok(tasks)
    }
    fn prepare_event(&self, event: QueuedEvent) -> RuntimeResult<PreparedEvent> {
        let record = self.instance(event.target)?;
        let mut handlers = record
            .program
            .handlers
            .iter()
            .enumerate()
            .filter(|(index, h)| {
                h.event == event.event
                    && event
                        .entry_filter
                        .as_ref()
                        .is_none_or(|filter| filter.contains(&(*index, h.entry)))
            })
            .map(|(_, h)| h.clone())
            .collect::<Vec<_>>();
        handlers.sort_by_key(|h| h.order);
        let mut waiters = self
            .scheduler
            .waiters
            .iter()
            .filter(|w| {
                w.target == event.target && w.event == event.event && event.sequence > w.barrier
            })
            .map(|w| (w.order, w.task))
            .collect::<Vec<_>>();
        waiters.sort_by_key(|w| w.0);
        let fanout = handlers
            .len()
            .checked_add(waiters.len())
            .ok_or_else(|| RuntimeError::new(RuntimeErrorKind::Budget, "fanout overflow"))?;
        if self
            .total_task_count()
            .checked_add(handlers.len())
            .is_none_or(|n| n > self.limits.tasks)
            || self
                .scheduler
                .ready_count()
                .checked_add(fanout)
                .is_none_or(|n| n > self.limits.ready_items)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "complete event fanout cannot fit; no partial delivery",
            ));
        }
        // Prepare every new VM before removing subscriptions or publishing queue work.
        let mut prepared = Vec::new();
        for handler in handlers {
            let entry = record.program.entries.get(&handler.entry).ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::UnknownEntry, "handler entry missing")
            })?;
            validate_program_arguments(
                &record.program,
                &entry.inputs,
                &event.values,
                self.value_limits(),
            )?;
            let task = SystemIdGenerator.generate();
            let scope = InvocationScope {
                run: self.run,
                owner: event.target.owner,
                instance: event.target,
                invocation: SystemIdGenerator.generate(),
                task,
            };
            let mut vm = ProgramInvocation::new_prepared(
                record.prepared.clone(),
                handler.entry,
                scope,
                event.values.as_ref().clone(),
                self.execution_limits,
            )
            .map_err(crate::instance::invocation_constructor_error)?;
            self.configure_task_debug(event.target, &mut vm)?;
            prepared.push((task, RuntimeTask { vm, scope }));
        }
        let bytes = prepared
            .iter()
            .map(|(_, task)| task.vm.retained_bytes())
            .fold(0usize, usize::saturating_add)
            .saturating_add(waiters.len().saturating_mul(event.bytes));
        if self
            .live_bytes()
            .checked_add(bytes)
            .is_none_or(|n| n > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "complete fanout allocation exceeds session capacity",
            ));
        }
        Ok(PreparedEvent {
            event,
            prepared,
            waiters,
            bytes,
        })
    }
    fn dispatch_events(
        &mut self,
        events: Vec<QueuedEvent>,
        allocation_limit: usize,
    ) -> RuntimeResult<usize> {
        let candidates = events
            .into_iter()
            .map(|event| self.prepare_event(event))
            .collect::<RuntimeResult<Vec<_>>>()?;
        let handlers = candidates
            .iter()
            .map(|candidate| candidate.prepared.len())
            .sum::<usize>();
        let fanout = candidates
            .iter()
            .map(|candidate| {
                candidate
                    .prepared
                    .len()
                    .saturating_add(candidate.waiters.len())
            })
            .sum::<usize>();
        let bytes = candidates
            .iter()
            .map(|candidate| candidate.bytes)
            .fold(0usize, usize::saturating_add);
        if self
            .total_task_count()
            .checked_add(handlers)
            .is_none_or(|n| n > self.limits.tasks)
            || self
                .scheduler
                .ready_count()
                .checked_add(fanout)
                .is_none_or(|n| n > self.limits.ready_items)
            || self
                .live_bytes()
                .checked_add(bytes)
                .is_none_or(|n| n > self.limits.live_bytes)
            || bytes > allocation_limit
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "complete Host event group fanout cannot fit; no partial delivery",
            ));
        }
        let wake = candidates
            .iter()
            .flat_map(|candidate| candidate.waiters.iter().map(|(_, task)| *task))
            .collect::<BTreeSet<_>>();
        self.scheduler
            .waiters
            .retain(|waiter| !wake.contains(&waiter.task));
        for candidate in candidates {
            let event = candidate.event;
            for (task, vm) in candidate.prepared {
                self.scheduler.tasks.insert(task, vm);
                self.scheduler
                    .enqueue(event.target.owner.owner, ReadyWork { task, resume: None });
            }
            for (_, task) in candidate.waiters {
                if let Some(record) = self.scheduler.tasks.get(&task) {
                    let owner = record.scope.owner.owner;
                    self.scheduler.enqueue(
                        owner,
                        ReadyWork {
                            task,
                            resume: Some(ResumePayload::Event {
                                event: event.event,
                                target: event.target,
                                values: event.values.as_ref().clone(),
                            }),
                        },
                    );
                }
            }
        }
        Ok(bytes)
    }
    pub fn complete_host_task(
        &mut self,
        ticket: HostTaskHandle,
        result: Result<HostValues, String>,
    ) -> RuntimeResult<()> {
        self.complete_task(ticket, result, None, false)
    }
    /// Typed library completion uses the same ticket, budget and FIFO admission gate.
    pub fn complete_library_task(
        &mut self,
        ticket: HostTaskHandle,
        result: Result<HostValues, LibraryCallError>,
    ) -> RuntimeResult<()> {
        self.complete_library_task_with_outcome(ticket, result)
            .map(|_| ())
    }
    /// Return only the result normalized by this Runtime and actually admitted
    /// to the FIFO. Queue-full or other rejection returns no success receipt.
    pub fn complete_library_task_with_outcome(
        &mut self,
        ticket: HostTaskHandle,
        result: Result<HostValues, LibraryCallError>,
    ) -> RuntimeResult<LibraryTaskCompletionOutcome> {
        self.public_number_completion_allowed(ticket, result.is_ok())?;
        self.animator_task_completion_allowed(ticket, result.is_ok())?;
        // A Named completion's map/String normalization is a real allocation.
        // Reserve before building PortId projections, using the actual suspended
        // scope and frozen binding; FIFO-full leaves the original ticket intact.
        let scope = self.completion_scope(ticket, true)?;
        let named = self
            .scheduler
            .host_tickets
            .get(&ticket)
            .and_then(|id| self.scheduler.tasks.get(id))
            .and_then(|task| task.vm.suspended_library_call())
            .is_some_and(|binding| binding.type_source().is_some());
        let _normalization_credit = if named {
            let bytes = match &result {
                Ok(values) => values.iter().try_fold(0usize, |bytes, (key, value)| {
                    bytes
                        .checked_add(key.len() + 256)
                        .and_then(|bytes| {
                            bytes.checked_add(crate::events::value_bytes(value).ok()?)
                        })
                        .ok_or_else(|| {
                            RuntimeError::new(
                                RuntimeErrorKind::Budget,
                                "Named completion size overflow",
                            )
                        })
                })?,
                Err(error) => error.retained_bytes(),
            };
            self.completion_preflight(ticket, bytes, true)?;
            Some(self.reserve_bytes_copy(scope.owner, bytes)?)
        } else {
            None
        };
        let task = self
            .scheduler
            .host_tickets
            .get(&ticket)
            .and_then(|id| self.scheduler.tasks.get(id))
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "late, consumed or foreign library ticket",
                )
            })?;
        let receiving_program = self.instance(task.scope.instance)?.program.clone();
        let binding = task.vm.suspended_library_call().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "library result targets a non-library task",
            )
        })?;
        let result = result
            .and_then(|values| {
                let named = values
                    .into_iter()
                    .map(|(key, value)| {
                        key.parse().map(|id| (id, value)).map_err(|_| {
                            LibraryCallError::new(
                                LibraryCallErrorKind::Protocol,
                                "cell.library.port",
                                "completion key is not a stable PortId",
                            )
                        })
                    })
                    .collect::<Result<NamedValues, _>>()?;
                Ok(binding
                    .validate_outputs_in(
                        &receiving_program.types,
                        named,
                        self.execution_limits.value_bytes,
                    )?
                    .into_iter()
                    .map(|(id, value)| (id.to_string(), value))
                    .collect())
            })
            .map_err(|error| error.attributed(binding, task.vm.source_location()));
        let (result, error) = match result {
            Ok(values) => (Ok(values), None),
            Err(error) => (Err(error.to_string()), Some(error)),
        };
        let error_kind = error.as_ref().map(|error| error.kind);
        self.complete_task(ticket, result, error, true)?;
        Ok(LibraryTaskCompletionOutcome { error_kind })
    }
    fn complete_task(
        &mut self,
        ticket: HostTaskHandle,
        result: Result<HostValues, String>,
        library_error: Option<LibraryCallError>,
        library: bool,
    ) -> RuntimeResult<()> {
        let bytes = match &result {
            Ok(values) => values.iter().try_fold(0usize, |n, (key, value)| {
                n.checked_add(key.len())
                    .and_then(|n| n.checked_add(crate::events::value_bytes(value).ok()?))
                    .ok_or_else(|| {
                        RuntimeError::new(RuntimeErrorKind::Budget, "host completion size overflow")
                    })
            })?,
            Err(message) => message.len(),
        }
        .saturating_add(
            library_error
                .as_ref()
                .map_or(0, LibraryCallError::retained_bytes),
        );
        let scope = self.completion_preflight(ticket, bytes, library)?;
        let result = match result {
            Ok(values) => Ok(self.admit_host_values(scope.instance, values)?),
            Err(error) => Err(error),
        };
        self.commit_completion(ticket, scope, result, library_error, library);
        Ok(())
    }
    pub(crate) fn completion_preflight(
        &self,
        ticket: HostTaskHandle,
        bytes: usize,
        library: bool,
    ) -> RuntimeResult<InvocationScope> {
        let scope = self.completion_scope(ticket, library)?;
        if bytes > self.limits.event_bytes
            || self
                .live_bytes()
                .checked_add(bytes)
                .is_none_or(|n| n > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "host completion payload exceeds queue budget",
            ));
        }
        if self.scheduler.ready_count() >= self.limits.ready_items {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "host completion queue full",
            ));
        }
        Ok(scope)
    }
    pub(crate) fn completion_scope(
        &self,
        ticket: HostTaskHandle,
        library: bool,
    ) -> RuntimeResult<InvocationScope> {
        self.instance(ticket.instance)?;
        let task_id = self.scheduler.host_tickets.get(&ticket).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "late, consumed or foreign host ticket",
            )
        })?;
        let task = self.scheduler.tasks.get(task_id).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "host completion task is gone",
            )
        })?;
        if task.scope.instance != ticket.instance
            || task.vm.suspended_library_call().is_some() != library
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "completion protocol differs from suspended call",
            ));
        }
        Ok(task.scope)
    }
    pub(crate) fn commit_completion(
        &mut self,
        ticket: HostTaskHandle,
        scope: InvocationScope,
        result: Result<HostValues, String>,
        library_error: Option<LibraryCallError>,
        library: bool,
    ) {
        self.public.library_number_tasks.remove(&ticket);
        self.library_observations.remove_ticket(ticket);
        self.library_animator_tasks.remove_ticket(ticket);
        self.library_bytes_inputs.remove(&ticket);
        self.library_typed_inputs.remove(&ticket);
        self.scheduler.host_tickets.remove(&ticket);
        let task = scope.task;
        let owner = scope.owner.owner;
        self.scheduler.enqueue(
            owner,
            ReadyWork {
                task,
                resume: Some(if library {
                    ResumePayload::LibraryTask {
                        ticket,
                        result: match result {
                            Ok(values) => Ok(values),
                            Err(_) => Err(library_error.expect("typed error retained")),
                        },
                    }
                } else {
                    ResumePayload::HostTask { ticket, result }
                }),
            },
        );
    }
    /// Correlate a failed structural Host installation to its exact paused continuation.
    /// Retires only that invocation; the shared Run and independent mounted owners survive.
    pub fn report_host_install_failure(
        &mut self,
        scope: InvocationScope,
        message: String,
    ) -> RuntimeResult<()> {
        scope
            .validate()
            .map_err(|message| RuntimeError::new(RuntimeErrorKind::InvalidHandle, message))?;
        self.instance(scope.instance)?;
        let record = self
            .scheduler
            .tasks
            .get(&scope.task)
            .filter(|task| task.scope == scope)
            .filter(|task| {
                matches!(task.vm.state(), InvocationState::Yielded)
                    || self
                        .debug
                        .installing
                        .as_ref()
                        .is_some_and(|record| record.identity.scope == scope)
            })
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "Host install result belongs to a retired or different invocation",
                )
            })?;
        let source = record.vm.source_location();
        self.library_observations.retire_task(scope.task);
        self.library_animator_tasks.retire_task(scope.task);
        let mut task = self.scheduler.tasks.remove(&scope.task).unwrap();
        self.retain_debug_terminal(&task, DebugTargetState::Faulted, Some(&message));
        let mut error = RuntimeError::new(RuntimeErrorKind::Host, message);
        error.scope = Some(Box::new(scope));
        error.source = source.map(Box::new);
        self.diagnose(error);
        {
            let mut bridge = RuntimeHost {
                session: self,
                dispatcher: &mut crate::host::NullHost,
            };
            task.vm.cancel(&mut bridge);
        }
        self.finish_public_vm(scope.task, Err("public Host installation failed".into()));
        self.scheduler.active.retain(|_, task| *task != scope.task);
        self.scheduler
            .waiters
            .retain(|waiter| waiter.task != scope.task);
        self.scheduler.timers.retain(|_, task| *task != scope.task);
        self.scheduler
            .host_tickets
            .retain(|_, task| *task != scope.task);
        for queue in self.scheduler.ready.values_mut() {
            queue.retain(|work| work.task != scope.task);
        }
        if self
            .scheduler
            .ready
            .get(&scope.owner.owner)
            .is_some_and(|queue| !queue.is_empty())
        {
            self.scheduler.mark_ready(scope.owner.owner);
        }
        if self
            .debug
            .selected
            .as_ref()
            .is_some_and(|selection| selection.scope == scope)
        {
            self.clear_debug_selection();
        }
        self.update_completion();
        Ok(())
    }
    pub fn tick_clock(
        &mut self,
        clock: &dyn RuntimeClock,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<TickReport> {
        let now = clock.now();
        let elapsed = match self.last_clock {
            Some(before) => now.checked_sub(before).ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Clock, "clock moved backwards")
            })?,
            None => Duration::ZERO,
        };
        self.last_clock = Some(now);
        self.tick(elapsed, host)
    }
    pub fn tick(
        &mut self,
        elapsed: Duration,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<TickReport> {
        self.ensure_open()?;
        let mut report = TickReport::default();
        let mut tick_allocated = 0usize;
        if host.safe_point_required() {
            return Ok(report);
        }
        if self.state == RunState::Paused {
            return Ok(report);
        }
        let (numeric_steps, numeric_bytes) = self.advance_numeric_slice(
            host,
            self.limits.owner_slice_steps.min(self.limits.frame_steps),
            self.limits.allocation_bytes_per_tick,
        );
        report.steps += numeric_steps;
        tick_allocated = tick_allocated.saturating_add(numeric_bytes);
        self.active_time = self
            .active_time
            .checked_add(elapsed)
            .ok_or_else(|| RuntimeError::new(RuntimeErrorKind::Clock, "active clock overflow"))?;
        let due = self
            .scheduler
            .timers
            .range(..=(self.active_time, u64::MAX))
            .map(|(key, task)| (*key, *task))
            .collect::<Vec<_>>();
        for (key, task) in due {
            if self.scheduler.ready_count() >= self.limits.ready_items {
                break;
            }
            self.scheduler.timers.remove(&key);
            if let Some(record) = self.scheduler.tasks.get(&task) {
                self.scheduler.enqueue(
                    record.scope.owner.owner,
                    ReadyWork {
                        task,
                        resume: Some(ResumePayload::DelayElapsed),
                    },
                );
            }
        }
        while report.dispatched_events < self.limits.events_per_tick {
            if let Some(front) = self.events.events.front() {
                let group_count = front
                    .group_last
                    .map_or(1, |last| (last - front.sequence + 1) as usize);
                if group_count
                    > self
                        .limits
                        .events_per_tick
                        .saturating_sub(report.dispatched_events)
                {
                    break;
                }
            }
            let Some(event) = self.events.pop() else {
                break;
            };
            let target = event.target;
            let group = event.group_last;
            let mut batch = vec![event];
            if let Some(last) = group {
                while batch.last().unwrap().sequence < last {
                    let next = self
                        .events
                        .pop()
                        .expect("validated Host group remains contiguous");
                    debug_assert_eq!(next.group_last, Some(last));
                    batch.push(next);
                }
            }
            report.dispatched_events += batch.len();
            match self.dispatch_events(
                batch,
                self.limits
                    .allocation_bytes_per_tick
                    .saturating_sub(tick_allocated),
            ) {
                Ok(bytes) => tick_allocated = tick_allocated.saturating_add(bytes),
                Err(error) => {
                    let fatal = error.kind == RuntimeErrorKind::Budget;
                    self.diagnose(error);
                    self.record_instance_fault(target, fatal, host);
                    report.faults += 1;
                }
            }
        }
        self.flush_public_replies();
        self.flush_service_replies();
        while report.steps < (self.limits.frame_steps as u64)
            && tick_allocated < self.limits.allocation_bytes_per_tick
        {
            let Some(owner) = self.scheduler.fair.pop_front() else {
                break;
            };
            self.scheduler.scheduled.remove(&owner);
            let task_id =
                if let Some(task) = self.scheduler.active.get(&owner) {
                    *task
                } else {
                    let Some(work) = self.take_sync_ready_work(owner) else {
                        continue;
                    };
                    if self.public.requests.get(&work.task).is_some_and(|request| {
                        !matches!(request.work, crate::public::PublicWork::Vm)
                    }) {
                        self.scheduler.active.insert(owner, work.task);
                        work.task
                    } else {
                        let Some(receiving_scope) =
                            self.scheduler.tasks.get(&work.task).map(|task| task.scope)
                        else {
                            continue;
                        };
                        if let Some(payload) = &work.resume
                            && let Err(error) =
                                self.validate_resume_references(receiving_scope.instance, payload)
                        {
                            self.retain_debug_task_failure(work.task, &error.message);
                            self.diagnose(error);
                            self.cancel_runtime_task(work.task, host);
                            report.faults += 1;
                            continue;
                        }
                        let Some(task) = self.scheduler.tasks.get_mut(&work.task) else {
                            continue;
                        };
                        if let Some(payload) = work.resume {
                            if let Err(message) = task.vm.resume(payload.clone()) {
                                let mut error =
                                    RuntimeError::new(RuntimeErrorKind::Protocol, message.clone());
                                error.scope = Some(Box::new(task.scope));
                                error.source = task.vm.source_location().map(Box::new);
                                error.library_error =
                                    task.vm.library_error().cloned().map(Box::new);
                                self.retain_debug_task_failure(work.task, &message);
                                if error.library_error.is_some() {
                                    error.kind = RuntimeErrorKind::Host;
                                }
                                self.diagnose(error);
                                self.cancel_runtime_task(work.task, host);
                                report.faults += 1;
                                if self
                                    .scheduler
                                    .ready
                                    .get(&owner)
                                    .is_some_and(|queue| !queue.is_empty())
                                {
                                    self.scheduler.mark_ready(owner);
                                }
                                continue;
                            }
                            self.consume_sync_receipt_for_task(work.task, &payload);
                        }
                        self.scheduler.active.insert(owner, work.task);
                        work.task
                    }
                };
            if let Some(result) = self.process_public_work(task_id, host) {
                self.scheduler.active.remove(&owner);
                report.steps += 1;
                if let Err(error) = result {
                    self.diagnose(error);
                    report.faults += 1;
                }
                if self
                    .scheduler
                    .ready
                    .get(&owner)
                    .is_some_and(|q| !q.is_empty())
                {
                    self.scheduler.mark_ready(owner);
                }
                continue;
            }
            let Some(mut task) = self.scheduler.tasks.remove(&task_id) else {
                self.scheduler.active.remove(&owner);
                continue;
            };
            if self.instance(task.scope.instance).is_err() {
                self.library_observations.retire_task(task_id);
                self.library_animator_tasks.retire_task(task_id);
                self.scheduler.active.remove(&owner);
                self.finish_public_vm(task_id, Err("public target is no longer live".into()));
                continue;
            }
            let slice = (self.limits.owner_slice_steps.min(
                self.limits
                    .frame_steps
                    .saturating_sub(report.steps as usize),
            ))
            .min(u32::MAX as usize) as u32;
            let before_bytes = self.live_bytes().saturating_add(task.vm.retained_bytes());
            self.inflight_allocation = Some((task.scope, task.vm.retained_bytes()));
            let mut result = {
                let mut bridge = RuntimeHost {
                    session: self,
                    dispatcher: host,
                };
                task.vm.step(&mut bridge, slice)
            };
            self.inflight_allocation = None;
            let after_bytes = self.live_bytes().saturating_add(task.vm.retained_bytes());
            tick_allocated =
                tick_allocated.saturating_add(after_bytes.saturating_sub(before_bytes));
            if after_bytes > self.limits.live_bytes
                || tick_allocated > self.limits.allocation_bytes_per_tick
            {
                self.retain_debug_terminal(
                    &task,
                    DebugTargetState::Faulted,
                    Some("session live allocation or per-tick allocation limit exceeded"),
                );
                let mut bridge = RuntimeHost {
                    session: self,
                    dispatcher: host,
                };
                task.vm.cancel(&mut bridge);
                result.state = InvocationState::Faulted(
                    "session live allocation or per-tick allocation limit exceeded".into(),
                );
            }
            report.steps += u64::from(result.steps_consumed.max(1));
            match result.state {
                InvocationState::DebugPaused(pause) => {
                    let scope = task.scope;
                    self.scheduler.tasks.insert(task_id, task);
                    self.record_debug_pause(scope, &pause)?;
                    self.scheduler.mark_ready(owner);
                    break;
                }
                InvocationState::Ready | InvocationState::Yielded => {
                    report.yielded += 1;
                    self.scheduler.tasks.insert(task_id, task);
                    self.scheduler.mark_ready(owner);
                }
                InvocationState::Suspended(reason) => {
                    self.scheduler.active.remove(&owner);
                    let immediate = match &reason {
                        Suspension::HostTask { ticket } => Some(*ticket),
                        _ => None,
                    };
                    let registration = self.register_suspension(task_id, &task, reason);
                    if let Err(error) = registration {
                        self.library_observations.retire_task(task_id);
                        self.library_animator_tasks.retire_task(task_id);
                        self.retain_debug_terminal(
                            &task,
                            DebugTargetState::Faulted,
                            Some(&error.message),
                        );
                        self.diagnose(error);
                        let mut bridge = RuntimeHost {
                            session: self,
                            dispatcher: host,
                        };
                        task.vm.cancel(&mut bridge);
                        report.faults += 1;
                    } else {
                        self.scheduler.tasks.insert(task_id, task);
                        if let Some(ticket) = immediate {
                            self.finish_preparing_public_receipt(ticket);
                        }
                    }
                }
                InvocationState::Completed(values) => {
                    self.library_observations.retire_task(task_id);
                    self.library_animator_tasks.retire_task(task_id);
                    self.library_bytes_inputs
                        .retain(|_, input| input.scope.task != task_id);
                    self.library_typed_inputs
                        .retain(|_, input| input.scope.task != task_id);
                    self.retain_debug_terminal(&task, DebugTargetState::Completed, None);
                    self.scheduler.active.remove(&owner);
                    if self.finish_public_vm(task_id, Ok(values.clone())) {
                        report.completed += 1;
                        if self
                            .scheduler
                            .ready
                            .get(&owner)
                            .is_some_and(|queue| !queue.is_empty())
                        {
                            self.scheduler.mark_ready(owner);
                        }
                        continue;
                    }
                    report.completed += 1;
                    if self.scheduler.completed.len() == self.limits.diagnostics {
                        self.scheduler.completed.pop_front();
                    }
                    let bytes = crate::events::values_bytes(&values).unwrap_or(usize::MAX);
                    while self.live_bytes().saturating_add(bytes) > self.limits.live_bytes
                        && !self.scheduler.completed.is_empty()
                    {
                        self.scheduler.completed.pop_front();
                    }
                    if self.live_bytes().saturating_add(bytes) <= self.limits.live_bytes {
                        self.scheduler.completed.push_back(
                            TaskCompletion {
                                scope: task.scope,
                                values,
                            },
                            bytes,
                        );
                    } else {
                        let mut error = RuntimeError::new(
                            RuntimeErrorKind::Budget,
                            "completed result cannot fit bounded observation storage",
                        );
                        error.scope = Some(Box::new(task.scope));
                        self.diagnose(error);
                        report.faults += 1;
                    }
                }
                InvocationState::Cancelled => {
                    self.library_observations.retire_task(task_id);
                    self.library_animator_tasks.retire_task(task_id);
                    self.library_bytes_inputs
                        .retain(|_, input| input.scope.task != task_id);
                    self.library_typed_inputs
                        .retain(|_, input| input.scope.task != task_id);
                    self.retain_debug_terminal(&task, DebugTargetState::Cancelled, None);
                    self.scheduler.active.remove(&owner);
                    self.finish_public_vm(task_id, Err("public callee cancelled".into()));
                }
                InvocationState::Faulted(message) => {
                    let pause = self.debug.pause_on_execution_limit
                        && ExecutionLimitFault::from_message(&message).is_some();
                    self.library_observations.retire_task(task_id);
                    self.library_animator_tasks.retire_task(task_id);
                    self.library_bytes_inputs
                        .retain(|_, input| input.scope.task != task_id);
                    self.library_typed_inputs
                        .retain(|_, input| input.scope.task != task_id);
                    self.retain_debug_terminal(&task, DebugTargetState::Faulted, Some(&message));
                    self.scheduler.active.remove(&owner);
                    self.finish_public_vm(task_id, Err(message.clone()));
                    let mut error = RuntimeError::new(RuntimeErrorKind::Host, message);
                    error.scope = Some(Box::new(task.scope));
                    error.source = task.vm.source_location().map(Box::new);
                    error.library_error = task.vm.library_error().cloned().map(Box::new);
                    self.diagnose(error);
                    {
                        let mut bridge = RuntimeHost {
                            session: self,
                            dispatcher: host,
                        };
                        task.vm.cancel(&mut bridge);
                    }
                    self.record_instance_fault(task.scope.instance, false, host);
                    report.faults += 1;
                    if pause {
                        self.state = RunState::Paused;
                    }
                }
            }
            if self
                .scheduler
                .ready
                .get(&owner)
                .is_some_and(|q| !q.is_empty())
            {
                self.scheduler.mark_ready(owner);
            }
            if self.state == RunState::Paused || host.safe_point_required() {
                break;
            }
        }
        if self.state == RunState::Paused {
            self.prune_prepared_programs();
            return Ok(report);
        }
        while report.steps < self.limits.frame_steps as u64
            && tick_allocated < self.limits.allocation_bytes_per_tick
            && self.numeric_batches.active() > 0
            && !host.safe_point_required()
        {
            let (used, bytes) = self.advance_numeric_slice(
                host,
                self.limits
                    .frame_steps
                    .saturating_sub(report.steps as usize),
                self.limits
                    .allocation_bytes_per_tick
                    .saturating_sub(tick_allocated),
            );
            if used == 0 {
                break;
            }
            report.steps = report.steps.saturating_add(used);
            tick_allocated = tick_allocated.saturating_add(bytes);
        }
        self.prune_prepared_programs();
        self.update_completion();
        Ok(report)
    }
    pub(crate) fn register_suspension(
        &mut self,
        id: TaskId,
        task: &RuntimeTask,
        reason: Suspension,
    ) -> RuntimeResult<()> {
        let order = self.scheduler.next_order()?;
        match reason {
            Suspension::Delay(duration) => {
                let deadline = self
                    .active_time
                    .checked_add(duration)
                    .ok_or_else(|| RuntimeError::new(RuntimeErrorKind::Clock, "timer overflow"))?;
                self.scheduler.timers.insert((deadline, order), id);
            }
            Suspension::WaitEvent { event, target } => {
                let target_record = self.instance(target)?;
                if !target_record.program.event_schemas.contains_key(&event) {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch,
                        "wait event is undeclared",
                    ));
                }
                if target != task.scope.instance
                    && !target_record.program.public_events.contains(&event)
                {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::InvalidHandle,
                        "cross-instance wait is not a public interface",
                    ));
                }
                if self
                    .scheduler
                    .waiters
                    .len()
                    .saturating_add(self.public_subscription_count())
                    >= self.limits.waiters
                {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::Budget,
                        "waiter capacity exceeded",
                    ));
                }
                self.scheduler.waiters.push(Waiter {
                    task: id,
                    target,
                    event,
                    barrier: self.events.last_sequence,
                    order,
                });
            }
            Suspension::HostTask { ticket } => {
                if ticket.instance != task.scope.instance
                    || self.scheduler.host_tickets.contains_key(&ticket)
                {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::InvalidHandle,
                        "host ticket scope or identity mismatch",
                    ));
                }
                self.scheduler.host_tickets.insert(ticket, id);
            }
        }
        Ok(())
    }
    fn record_instance_fault(
        &mut self,
        instance: InstanceHandle,
        fatal: bool,
        host: &mut dyn HostDispatcher,
    ) {
        let Some(record) = self
            .instances
            .get_mut(&instance.instance)
            .filter(|record| record.handle == instance)
        else {
            return;
        };
        record.faults = record.faults.saturating_add(1);
        if !fatal && record.faults < self.limits.instance_faults {
            return;
        }
        let tasks = self
            .scheduler
            .tasks
            .iter()
            .filter(|(_, task)| task.scope.instance == instance)
            .map(|(id, _)| *id)
            .collect::<BTreeSet<_>>();
        self.numeric_batches.retire_instance(instance);
        // Cancellation uses the still-live scope before invalidating the instance.
        for id in &tasks {
            self.library_observations.retire_task(*id);
            self.library_animator_tasks.retire_task(*id);
            if let Some(mut task) = self.scheduler.tasks.remove(id) {
                let mut bridge = RuntimeHost {
                    session: self,
                    dispatcher: host,
                };
                task.vm.cancel(&mut bridge);
            }
        }
        self.scheduler
            .waiters
            .retain(|waiter| !tasks.contains(&waiter.task));
        self.scheduler
            .timers
            .retain(|_, task| !tasks.contains(task));
        self.scheduler
            .host_tickets
            .retain(|_, task| !tasks.contains(task));
        self.scheduler
            .active
            .retain(|_, task| !tasks.contains(task));
        for queue in self.scheduler.ready.values_mut() {
            queue.retain(|work| !tasks.contains(&work.task));
        }
        self.events.retain(|event| event.target != instance);
        if let Some(record) = self.instances.get_mut(&instance.instance) {
            record.faulted = true;
        }
    }
    fn update_completion(&mut self) {
        let live_sources = self.owners.records.values().any(|r| {
            r.state == OwnerState::Ready
                && !matches!(r.kind, OwnerKind::Application | OwnerKind::Blueprint)
        });
        if self.sources_sealed
            && !live_sources
            && self.scheduler.tasks.is_empty()
            && self.numeric_batches.active() == 0
            && self.service_count() == 0
            && self.events.events.is_empty()
        {
            self.state = RunState::Completed;
        }
    }
    pub fn take_completed(&mut self) -> Vec<TaskCompletion> {
        self.scheduler.completed.take()
    }
    pub fn observe(&self) -> RunObservation {
        RunObservation {
            run: self.run,
            state: self.state,
            active_time: self.active_time,
            owners: self.owners.records.len(),
            instances: self.instances.len(),
            faulted_instances: self
                .instances
                .values()
                .filter(|instance| instance.faulted)
                .count(),
            tasks: self
                .scheduler
                .tasks
                .len()
                .saturating_add(self.numeric_batches.active()),
            service_waits: self.service_count(),
            waiting: self.scheduler.waiters.len()
                + self.scheduler.timers.len()
                + self.scheduler.host_tickets.len(),
            queued_events: self.events.events.len(),
            ready_items: self
                .scheduler
                .ready_count()
                .saturating_add(self.numeric_batches.active()),
            source_stale: self.source_stale,
            diagnostics_total: self.diagnostics_total,
            diagnostics: self.diagnostics.iter().cloned().collect(),
        }
    }
    pub(crate) fn cancel_runtime_task(&mut self, id: TaskId, host: &mut dyn HostDispatcher) {
        self.library_observations.retire_task(id);
        self.library_animator_tasks.retire_task(id);
        self.retain_debug_task_cancellation(id);
        self.debug.cross_steps.remove(&id);
        self.debug
            .cross_steps
            .retain(|_, step| step.caller.task != id);
        self.public
            .sync_receipts
            .retain(|_, scope| scope.task != id);
        if self
            .debug
            .selected
            .as_ref()
            .is_some_and(|selected| selected.scope.task == id)
        {
            self.clear_debug_selection();
        }
        let owner = self
            .scheduler
            .tasks
            .get(&id)
            .map(|task| task.scope.owner.owner);
        if let Some(mut task) = self.scheduler.tasks.remove(&id) {
            let mut bridge = RuntimeHost {
                session: self,
                dispatcher: host,
            };
            task.vm.cancel(&mut bridge);
        }
        self.scheduler.waiters.retain(|waiter| waiter.task != id);
        self.scheduler.timers.retain(|_, task| *task != id);
        self.scheduler.host_tickets.retain(|_, task| *task != id);
        self.scheduler.active.retain(|_, task| *task != id);
        for queue in self.scheduler.ready.values_mut() {
            queue.retain(|work| work.task != id);
        }
        if let Some(owner) = owner {
            if self.scheduler.active.contains_key(&owner)
                || self
                    .scheduler
                    .ready
                    .get(&owner)
                    .is_some_and(|q| !q.is_empty())
            {
                self.scheduler.mark_ready(owner);
            } else {
                self.scheduler.fair.retain(|scheduled| *scheduled != owner);
                self.scheduler.scheduled.remove(&owner);
            }
        }
    }
    pub(crate) fn cancel_owner_work(
        &mut self,
        ids: &BTreeSet<OwnerId>,
        host: &mut dyn HostDispatcher,
    ) {
        self.numeric_batches.retire_owners(ids);
        for owner in self
            .owners
            .records
            .values()
            .filter(|owner| ids.contains(&owner.handle.owner))
        {
            self.bytes.retire_owner(owner.handle);
        }
        self.scheduler
            .completed
            .retain(|completion| !ids.contains(&completion.scope.owner.owner));
        self.library_observations.retire_owners(ids);
        self.library_animator_tasks.retire_owners(ids);
        self.library_bytes_inputs
            .retain(|_, input| !ids.contains(&input.scope.owner.owner));
        self.library_typed_inputs
            .retain(|_, input| !ids.contains(&input.scope.owner.owner));
        self.retire_debug_history_owners(ids);
        self.debug
            .policies
            .retain(|instance, _| !ids.contains(&instance.owner.owner));
        self.public_slots
            .slots
            .retain(|(owner, _), _| !ids.contains(&owner.owner));
        self.public_slots
            .sources
            .retain(|owner, _| !ids.contains(&owner.owner));
        self.retire_public_owners(ids, host);
        self.retire_services(ids, host);
        let tasks = self
            .scheduler
            .tasks
            .iter()
            .filter(|(_, t)| ids.contains(&t.scope.owner.owner))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        let mut tasks = tasks.into_iter().collect::<BTreeSet<_>>();
        tasks.extend(
            self.scheduler
                .waiters
                .iter()
                .filter(|waiter| ids.contains(&waiter.target.owner.owner))
                .map(|waiter| waiter.task),
        );
        for id in tasks {
            self.library_observations.retire_task(id);
            self.library_animator_tasks.retire_task(id);
            if let Some(mut task) = self.scheduler.tasks.remove(&id) {
                let mut bridge = RuntimeHost {
                    session: self,
                    dispatcher: host,
                };
                task.vm.cancel(&mut bridge);
            }
        }
        self.retire_public_receipts(ids);
        self.scheduler.waiters.retain(|w| {
            !ids.contains(&w.target.owner.owner) && self.scheduler.tasks.contains_key(&w.task)
        });
        self.scheduler
            .timers
            .retain(|_, task| self.scheduler.tasks.contains_key(task));
        self.scheduler
            .host_tickets
            .retain(|_, task| self.scheduler.tasks.contains_key(task));
        self.scheduler.ready.retain(|owner, _| !ids.contains(owner));
        self.scheduler
            .active
            .retain(|owner, _| !ids.contains(owner));
        self.scheduler.fair.retain(|owner| !ids.contains(owner));
        self.scheduler
            .scheduled
            .retain(|owner| !ids.contains(owner));
        self.events
            .retain(|event| !ids.contains(&event.target.owner.owner));
        self.finish_retiring_services();
    }
    pub fn destroy_owner(
        &mut self,
        owner: OwnerHandle,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<()> {
        self.owner_context(owner)?;
        let descendants = self.owners.descendants(owner);
        let ids = descendants.iter().map(|o| o.owner).collect::<BTreeSet<_>>();
        self.cancel_owner_work(&ids, host);
        self.instances
            .retain(|_, i| !ids.contains(&i.handle.owner.owner));
        self.prune_prepared_programs();
        self.objects
            .retain(|_, o| !ids.contains(&o.handle.owner.owner));
        self.events.retain(|e| !ids.contains(&e.target.owner.owner));
        for handle in descendants.into_iter().rev() {
            self.owners.records.remove(&handle.owner);
            host.retire_owner(handle);
        }
        self.update_completion();
        Ok(())
    }
    pub fn stop(&mut self, host: &mut dyn HostDispatcher) {
        let roots = self
            .owners
            .records
            .values()
            .filter(|o| o.parent.is_none())
            .map(|o| o.handle)
            .collect::<Vec<_>>();
        for owner in roots {
            let _ = self.close_owner(owner, host);
        }
        self.numeric_batches = Default::default();
        self.library_observations = Default::default();
        self.library_animator_tasks = Default::default();
        self.library_types.clear();
        self.bytes.retire();
        self.scheduler.completed.clear();
        self.library_bytes_inputs.clear();
        self.library_typed_inputs.clear();
        self.events.events.clear();
        self.events.bytes = 0;
        self.clear_debug_selection();
        self.clear_debug_history();
        self.prune_prepared_programs();
        self.state = RunState::Stopped;
    }
}
