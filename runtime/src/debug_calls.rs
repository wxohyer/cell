//! Cross-invocation continuation selection over the sole scheduler. A public Task
//! is causal ancestry, not a synchronous child frame or permission to advance it.
use crate::{public::PublicCallObservation, scheduler::ReadyWork, *};
use blueprint::*;

#[derive(Clone, Debug)]
pub struct DebugWait {
    pub source: Option<SourceLocation>,
    pub kind: DebugWaitKind,
}

#[derive(Clone, Debug)]
pub enum DebugWaitKind {
    Delay {
        remaining: std::time::Duration,
    },
    Event {
        event: blueprint_definition::EventId,
        target: InstanceHandle,
        barrier: u64,
    },
    HostTask {
        ticket: HostTaskHandle,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SyncDebugReturn {
    pub caller: InvocationScope,
    pub ticket: HostTaskHandle,
    pub command: DebugCommand,
    pub granularity: Option<DebugGranularity>,
}

impl RunSession {
    /// Read the sole scheduler's installed suspension. Pause freezes active time;
    /// no timer, event or Host completion is dispatched by inspection.
    pub fn debug_wait(&self, lease: &DebugTaskLease) -> RuntimeResult<Option<DebugWait>> {
        self.validate_debug_lease(lease)?;
        let task = self.scheduler.tasks.get(&lease.scope.task).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "waiting invocation retired",
            )
        })?;
        let kind = match task.vm.state() {
            InvocationState::Suspended(Suspension::Delay(_)) => {
                let deadline = self
                    .scheduler
                    .timers
                    .iter()
                    .find(|(_, id)| **id == lease.scope.task)
                    .map(|((deadline, _), _)| *deadline)
                    .ok_or_else(|| {
                        RuntimeError::new(
                            RuntimeErrorKind::NotReady,
                            "delay has no installed timer",
                        )
                    })?;
                DebugWaitKind::Delay {
                    remaining: deadline.saturating_sub(self.active_time),
                }
            }
            InvocationState::Suspended(Suspension::WaitEvent { event, target }) => {
                let waiter = self
                    .scheduler
                    .waiters
                    .iter()
                    .find(|waiter| {
                        waiter.task == lease.scope.task
                            && waiter.event == *event
                            && waiter.target == *target
                    })
                    .ok_or_else(|| {
                        RuntimeError::new(
                            RuntimeErrorKind::NotReady,
                            "event wait has no installed subscription",
                        )
                    })?;
                DebugWaitKind::Event {
                    event: *event,
                    target: *target,
                    barrier: waiter.barrier,
                }
            }
            InvocationState::Suspended(Suspension::HostTask { ticket }) => {
                DebugWaitKind::HostTask { ticket: *ticket }
            }
            _ => return Ok(None),
        };
        Ok(Some(DebugWait {
            source: task.vm.source_location(),
            kind,
        }))
    }
    /// Read actual pending cross-VM links. No arguments, variables, evaluation,
    /// synthetic frames, or scheduler mutation is exposed by this directory.
    pub fn debug_call_chain(
        &self,
        lease: &DebugTaskLease,
        limit: usize,
    ) -> RuntimeResult<Vec<PublicCallObservation>> {
        self.validate_debug_lease(lease)?;
        if limit == 0 || limit > self.execution_limits.depth {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "call chain limit exceeds depth budget",
            ));
        }
        let mut result = Vec::new();
        let mut scope = lease.scope;
        while let Some(request) = self.public.requests.get(&scope.task) {
            if request.target_scope != scope {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "public causal scope differs from selected invocation",
                ));
            }
            if result.len() == limit {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "call chain needs a larger explicit limit",
                ));
            }
            result.push(PublicCallObservation {
                caller: request.caller_scope,
                caller_effect: request.caller_effect.clone(),
                target: request.target_scope,
                ticket: request.ticket,
                kind: request.lease.kind(),
            });
            scope = request.caller_scope;
        }
        Ok(result)
    }

    fn synchronous_descendant(&self, mut task: TaskId, ancestor: TaskId) -> bool {
        for _ in 0..=self.execution_limits.depth {
            if task == ancestor {
                return true;
            }
            let Some(request) = self
                .public
                .requests
                .get(&task)
                .filter(|request| request.is_synchronous())
            else {
                return false;
            };
            task = request.caller_scope.task;
        }
        false
    }

    fn sync_owner_reservation(&self, owner: OwnerId) -> Option<InvocationScope> {
        self.public.sync_receipts.values().copied().find(|scope| {
            scope.owner.owner == owner
                && self
                    .scheduler
                    .tasks
                    .get(&scope.task)
                    .is_some_and(|task| task.scope == *scope)
                && !self.public.sync_receipts.values().any(|other| {
                    other.owner.owner == owner
                        && other.task != scope.task
                        && self.synchronous_descendant(scope.task, other.task)
                })
        })
    }

    fn sync_ready_index(&self, owner: OwnerId) -> Option<usize> {
        let queue = self.scheduler.ready.get(&owner)?;
        match self.sync_owner_reservation(owner) {
            Some(root) => queue
                .iter()
                .position(|work| self.synchronous_descendant(work.task, root.task)),
            None => (!queue.is_empty()).then_some(0),
        }
    }

    pub(crate) fn take_sync_ready_work(&mut self, owner: OwnerId) -> Option<ReadyWork> {
        let index = self.sync_ready_index(owner)?;
        self.scheduler.ready.get_mut(&owner)?.remove(index)
    }

    pub(crate) fn check_debug_call_fifo(&self, scope: InvocationScope) -> RuntimeResult<()> {
        let owner = scope.owner.owner;
        if self
            .sync_owner_reservation(owner)
            .is_some_and(|root| !self.synchronous_descendant(scope.task, root.task))
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "another invocation retains the Owner synchronous call segment",
            ));
        }
        if let Some(index) = self.sync_ready_index(owner) {
            let queue = &self.scheduler.ready[&owner];
            if queue.iter().any(|work| work.task == scope.task) && queue[index].task != scope.task {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::NotReady,
                    "debugging cannot advance an unrelated Owner FIFO predecessor",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn take_debug_call_work(&mut self, scope: InvocationScope) -> Option<ReadyWork> {
        let owner = scope.owner.owner;
        let index = self.sync_ready_index(owner)?;
        if self.scheduler.ready.get(&owner)?[index].task != scope.task {
            return None;
        }
        self.scheduler.ready.get_mut(&owner)?.remove(index)
    }

    pub(crate) fn consume_sync_receipt(&mut self, scope: InvocationScope, payload: &ResumePayload) {
        if let ResumePayload::HostTask { ticket, .. } = payload {
            self.consume_public_receipt(scope, *ticket);
        }
    }

    pub(crate) fn resume_parked_debug_calls(&mut self) -> RuntimeResult<()> {
        if self.scheduler.tasks.values().any(|task| {
            task.vm.debug_pause().is_some() && task.vm.debug_install_identity().is_some()
        }) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "a parked invocation still requires its exact Host installation",
            ));
        }
        // Selection changes can park a second real invocation. Continue is Run-wide,
        // so release every actual pause without executing any of their effects.
        for task in self.scheduler.tasks.values_mut() {
            if let Some(generation) = task.vm.debug_pause().map(|pause| pause.generation) {
                task.vm
                    .debug_resume(generation, DebugCommand::Continue)
                    .map_err(|message| RuntimeError::new(RuntimeErrorKind::Protocol, message))?;
            }
        }
        Ok(())
    }

    pub(crate) fn consume_sync_receipt_for_task(&mut self, id: TaskId, payload: &ResumePayload) {
        if let Some(scope) = self.scheduler.tasks.get(&id).map(|task| task.scope) {
            self.consume_sync_receipt(scope, payload);
        }
    }

    pub(crate) fn clear_cross_debug_requests(&mut self) {
        let callers = self
            .debug
            .cross_steps
            .values()
            .map(|step| step.caller)
            .collect::<Vec<_>>();
        for scope in callers {
            if let Some(task) = self
                .scheduler
                .tasks
                .get_mut(&scope.task)
                .filter(|task| task.scope == scope)
            {
                task.vm.debug_clear_step_request();
            }
        }
        self.debug.cross_steps.clear();
        self.debug.command = None;
    }

    pub(crate) fn prepare_cross_debug_command(
        &mut self,
        scope: InvocationScope,
        command: DebugCommand,
        granularity: Option<DebugGranularity>,
    ) -> RuntimeResult<()> {
        if command == DebugCommand::StepOut && !self.debug.cross_steps.contains_key(&scope.task) {
            if let Some(request) = self
                .public
                .requests
                .get(&scope.task)
                .filter(|request| request.is_synchronous())
            {
                if self.live_bytes().saturating_add(
                    std::mem::size_of::<SyncDebugReturn>() + std::mem::size_of::<TaskId>(),
                ) > self.limits.live_bytes
                {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::Budget,
                        "cross-call debug return exceeds live memory budget",
                    ));
                }
                self.debug.cross_steps.insert(
                    scope.task,
                    SyncDebugReturn {
                        caller: request.caller_scope,
                        ticket: request.ticket,
                        command: DebugCommand::StepInto,
                        granularity,
                    },
                );
            }
        }
        self.debug.command = Some((scope, command, granularity));
        Ok(())
    }

    pub(crate) fn transfer_sync_debug_call(
        &mut self,
        caller: InvocationScope,
        ticket: HostTaskHandle,
        steps: u64,
    ) -> RuntimeResult<Option<DebugAdvanceReport>> {
        let Some((id, target)) = self
            .public
            .requests
            .iter()
            .find(|(_, request)| {
                request.caller_scope == caller
                    && request.ticket == ticket
                    && request.is_synchronous()
            })
            .map(|(id, request)| (*id, request.target_scope))
        else {
            return Ok(None);
        };
        // Never run another target Owner's FIFO predecessor while StopWorld.
        if self.check_debug_call_fifo(target).is_err()
            || self
                .scheduler
                .active
                .get(&target.owner.owner)
                .is_some_and(|active| *active != id)
        {
            return Ok(None);
        }
        let Some(saved) = self.debug.cross_steps.get(&id).copied() else {
            let (command, granularity) = self
                .debug
                .command
                .filter(|(scope, _, _)| *scope == caller)
                .map_or(
                    (DebugCommand::StepInto, None),
                    |(_, command, granularity)| (command, granularity),
                );
            if self.live_bytes().saturating_add(
                std::mem::size_of::<SyncDebugReturn>() + std::mem::size_of::<TaskId>(),
            ) > self.limits.live_bytes
            {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "cross-call debug return exceeds live memory budget",
                ));
            }
            self.debug.cross_steps.insert(
                id,
                SyncDebugReturn {
                    caller,
                    ticket,
                    command,
                    granularity,
                },
            );
            return self.transfer_sync_debug_call(caller, ticket, steps);
        };
        let task = self
            .scheduler
            .tasks
            .get_mut(&id)
            .filter(|task| task.scope == target)
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "synchronous debug callee retired",
                )
            })?;
        if matches!(
            saved.command,
            DebugCommand::StepInto | DebugCommand::PauseNext
        ) && task.vm.debug_pause().is_none()
        {
            task.vm
                .debug_request_pause()
                .map_err(|message| RuntimeError::new(RuntimeErrorKind::Protocol, message))?;
        }
        let pause = task.vm.debug_pause().map(|pause| pause.generation);
        let state = if pause.is_some() {
            DebugTargetState::Paused
        } else {
            DebugTargetState::Yielded
        };
        self.debug.generation = self.debug.generation.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "debug generation exhausted")
        })?;
        self.debug.selected = Some(crate::debug::DebugSelection {
            scope: target,
            core_pause: pause,
            advancing: pause.is_none(),
        });
        self.debug.command = Some((
            target,
            if saved.command == DebugCommand::StepInto {
                DebugCommand::StepInto
            } else {
                DebugCommand::StepOver
            },
            saved.granularity,
        ));
        Ok(Some(DebugAdvanceReport {
            lease: Some(self.debug_lease()?),
            state,
            steps,
            install: None,
        }))
    }

    pub(crate) fn restore_sync_debug_caller(
        &mut self,
        saved: SyncDebugReturn,
        steps: u64,
    ) -> RuntimeResult<Option<DebugAdvanceReport>> {
        let Some(task) = self
            .scheduler
            .tasks
            .get_mut(&saved.caller.task)
            .filter(|task| task.scope == saved.caller)
        else {
            return Ok(None);
        };
        // The callee's immutable terminal snapshot has already been captured. Resume
        // only the retained caller's exact ticket; normal FIFO owns all other work.
        if !matches!(task.vm.state(), InvocationState::Suspended(Suspension::HostTask { ticket }) if *ticket == saved.ticket)
        {
            return Ok(None);
        }
        task.vm
            .debug_request_pause()
            .map_err(|message| RuntimeError::new(RuntimeErrorKind::Protocol, message))?;
        let generation = task
            .vm
            .debug_pause()
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::NotReady,
                    "caller has no stable public-return boundary",
                )
            })?
            .generation;
        let command = match saved.command {
            DebugCommand::StepOut => DebugCommand::StepInto,
            other => other,
        };
        match saved.granularity {
            Some(granularity) => {
                task.vm
                    .debug_resume_with_granularity(generation, command, granularity)
            }
            None => task.vm.debug_resume(generation, command),
        }
        .map_err(|message| RuntimeError::new(RuntimeErrorKind::Protocol, message))?;
        self.debug.generation = self.debug.generation.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "debug generation exhausted")
        })?;
        self.debug.selected = Some(crate::debug::DebugSelection {
            scope: saved.caller,
            core_pause: None,
            advancing: true,
        });
        self.debug.command = Some((saved.caller, command, saved.granularity));
        Ok(Some(DebugAdvanceReport {
            lease: Some(self.debug_lease()?),
            state: DebugTargetState::Yielded,
            steps,
            install: None,
        }))
    }
}
