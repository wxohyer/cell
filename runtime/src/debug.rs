//! Stop-world debugging of the sole scheduler's real invocations. No evaluation on reads.
use crate::*;
use blueprint::*;
use std::collections::BTreeMap;
cell_id::define_id!(pub struct DebugPermitId("bpdebugpermit"));
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugTaskLease {
    pub task: TaskHandle,
    pub scope: InvocationScope,
    pub pause_generation: u64,
    pub query_epoch: u64,
    pub host_generation: u64,
    pub core_pause_generation: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugFrameLease {
    pub task: DebugTaskLease,
    pub frame: FrameId,
}
#[derive(Clone, Debug)]
pub enum DebugTargetState {
    Queued,
    Active,
    Yielded,
    Waiting,
    Paused,
    Completed,
    Cancelled,
    Faulted,
}
#[derive(Clone, Debug)]
pub struct DebugTarget {
    pub task: TaskHandle,
    pub scope: InvocationScope,
    pub code_source: Option<DefinitionSourceKey>,
    pub endpoint_source: Option<FrozenResourceRef>,
    pub state: DebugTargetState,
    pub cursor: Option<DebugCursor>,
}
#[derive(Debug)]
pub struct DebugAdvanceReport {
    pub lease: Option<DebugTaskLease>,
    pub state: DebugTargetState,
    pub steps: u64,
    pub install: Option<DebugInstallPermit>,
}
/// Sealed, non-cloneable and not serializable. A client cannot supply this capability.
#[derive(Debug)]
pub struct DebugInstallPermit {
    id: DebugPermitId,
    lease: DebugTaskLease,
    identity: DebugInstallIdentity,
}
impl DebugInstallPermit {
    pub fn id(&self) -> DebugPermitId {
        self.id
    }
    pub fn lease(&self) -> &DebugTaskLease {
        &self.lease
    }
    pub fn identity(&self) -> &DebugInstallIdentity {
        &self.identity
    }
}
#[derive(Clone, Debug)]
pub(crate) struct DebugSelection {
    pub scope: InvocationScope,
    pub core_pause: Option<u64>,
    pub advancing: bool,
}
#[derive(Clone, Debug)]
pub(crate) struct InstallRecord {
    pub lease: DebugTaskLease,
    pub identity: DebugInstallIdentity,
}
#[derive(Default)]
pub(crate) struct RuntimeDebug {
    pub pause_on_execution_limit: bool,
    pub inspection: crate::debug_inspection::RuntimeInspection,
    pub generation: u64,
    pub host_generation: u64,
    pub selected: Option<DebugSelection>,
    pub stepping: Option<InvocationScope>,
    pub pending_effect: Option<DebugInstallIdentity>,
    pub permits: BTreeMap<DebugPermitId, InstallRecord>,
    pub installing: Option<InstallRecord>,
    pub policies: BTreeMap<InstanceHandle, DebugPolicy>,
    pub source_policies: BTreeMap<DefinitionSourceKey, DebugPolicy>,
    pub command: Option<(InvocationScope, DebugCommand, Option<DebugGranularity>)>,
    pub cross_steps: BTreeMap<TaskId, crate::debug_calls::SyncDebugReturn>,
}
impl RunSession {
    /// Editor opt-in. Capture alone never changes scheduling. The failed task
    /// retires normally; resume only advances the remaining session.
    pub fn set_pause_on_execution_limit(&mut self, enabled: bool) {
        self.debug.pause_on_execution_limit = enabled;
    }

    /// The Kernel remains the single policy source; UI adapters change only desired fields.
    pub fn debug_policy(&self, instance: InstanceHandle) -> RuntimeResult<DebugPolicy> {
        let record = self.instance(instance)?;
        Ok(self
            .effective_debug_policy(instance, &record.program)
            .cloned()
            .unwrap_or_default())
    }
    pub fn set_debug_policy(
        &mut self,
        instance: InstanceHandle,
        policy: DebugPolicy,
    ) -> RuntimeResult<()> {
        self.instance(instance)?;
        let mut overrides = self.debug.policies.clone();
        overrides.insert(instance, policy);
        self.replace_debug_policy_registry(self.debug.source_policies.clone(), overrides)
    }
    pub(crate) fn configure_task_debug(
        &self,
        instance: InstanceHandle,
        vm: &mut ProgramInvocation,
    ) -> RuntimeResult<()> {
        let record = self.instance(instance)?;
        if let Some(policy) = self.effective_debug_policy(instance, &record.program) {
            vm.set_debug_policy(policy.clone())
                .map_err(|m| RuntimeError::new(RuntimeErrorKind::Protocol, m))?;
        }
        self.configure_task_capture(vm)?;
        Ok(())
    }
    pub(crate) fn debug_bytes(&self) -> usize {
        crate::debug_source_policy::registry_bytes(
            &self.debug.source_policies,
            &self.debug.policies,
        ) + (self.debug.permits.len()
            + usize::from(self.debug.installing.is_some())
            + usize::from(self.debug.stepping.is_some()))
            * std::mem::size_of::<InstallRecord>()
            + self.debug.inspection.reserved_bytes
            + self.debug.cross_steps.len().saturating_mul(
                std::mem::size_of::<TaskId>()
                    + std::mem::size_of::<crate::debug_calls::SyncDebugReturn>(),
            )
    }
    pub fn debug_targets(&self, limit: usize) -> RuntimeResult<Vec<DebugTarget>> {
        if limit == 0 || limit > self.limits.tasks {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "debug target limit must fit task capacity",
            ));
        }
        if self.scheduler.tasks.len() > limit {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "debug target directory requires a larger explicit limit",
            ));
        }
        self.scheduler
            .tasks
            .values()
            .map(|task| {
                let record = self.instance(task.scope.instance)?;
                let (state, cursor) = match task.vm.state() {
                    InvocationState::DebugPaused(pause) => {
                        (DebugTargetState::Paused, Some(pause.cursor.clone()))
                    }
                    InvocationState::Suspended(_) => (DebugTargetState::Waiting, None),
                    InvocationState::Yielded => (DebugTargetState::Yielded, None),
                    InvocationState::Completed(_) => (DebugTargetState::Completed, None),
                    InvocationState::Cancelled => (DebugTargetState::Cancelled, None),
                    InvocationState::Faulted(_) => (DebugTargetState::Faulted, None),
                    InvocationState::Ready
                        if self.scheduler.active.get(&task.scope.owner.owner)
                            == Some(&task.scope.task) =>
                    {
                        (DebugTargetState::Active, None)
                    }
                    InvocationState::Ready => (DebugTargetState::Queued, None),
                };
                Ok(DebugTarget {
                    task: TaskHandle {
                        instance: task.scope.instance,
                        task: task.scope.task,
                        generation: 1,
                    },
                    scope: task.scope,
                    code_source: record.program.definition_source,
                    endpoint_source: record.source_resource,
                    state,
                    cursor,
                })
            })
            .collect()
    }
    pub(crate) fn record_debug_pause(
        &mut self,
        scope: InvocationScope,
        pause: &DebugPause,
    ) -> RuntimeResult<()> {
        self.debug.generation = self.debug.generation.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "debug pause generation exhausted")
        })?;
        self.debug.selected = Some(DebugSelection {
            scope,
            core_pause: Some(pause.generation),
            advancing: false,
        });
        self.debug.permits.clear();
        self.debug.pending_effect = None;
        self.state = RunState::Paused;
        Ok(())
    }
    pub fn debug_selection(&self) -> Option<DebugTaskLease> {
        self.debug_lease().ok()
    }
    pub(crate) fn debug_lease(&self) -> RuntimeResult<DebugTaskLease> {
        let selected =
            self.debug.selected.as_ref().ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::NotReady, "no debug selection")
            })?;
        self.instance(selected.scope.instance)?;
        if self.state != RunState::Paused
            || self
                .scheduler
                .tasks
                .get(&selected.scope.task)
                .is_none_or(|task| task.scope != selected.scope)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "selected invocation retired or resumed",
            ));
        }
        Ok(DebugTaskLease {
            task: TaskHandle {
                instance: selected.scope.instance,
                task: selected.scope.task,
                generation: 1,
            },
            scope: selected.scope,
            pause_generation: self.debug.generation,
            query_epoch: self.query_epoch,
            host_generation: self.debug.host_generation,
            core_pause_generation: selected.core_pause,
        })
    }
    pub(crate) fn validate_debug_lease(&self, lease: &DebugTaskLease) -> RuntimeResult<()> {
        if self.debug_lease()? != *lease {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "debug lease retired; query a fresh selected invocation",
            ));
        }
        Ok(())
    }
    pub(crate) fn clear_debug_selection(&mut self) {
        self.debug.selected = None;
        self.debug.stepping = None;
        self.debug.pending_effect = None;
        self.debug.permits.clear();
        self.clear_cross_debug_requests();
        // An already-consumed installation closure may retire its own origin; its one
        // accepted effect still finishes atomically before with_debug_install clears it.
    }
    fn selected_debug_mut(&mut self) -> RuntimeResult<&mut DebugSelection> {
        self.debug
            .selected
            .as_mut()
            .ok_or_else(|| RuntimeError::new(RuntimeErrorKind::NotReady, "no debug selection"))
    }
}

impl RunSession {
    pub fn debug_pause(
        &mut self,
        task: TaskHandle,
        host_generation: u64,
    ) -> RuntimeResult<DebugTaskLease> {
        self.ensure_open()?;
        if self.debug.installing.is_some() || !self.debug.permits.is_empty() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "pending exact installation must finish before selecting another task",
            ));
        }
        if task.generation != 1 || task.instance.owner.run != self.run {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "foreign debug task handle",
            ));
        }
        self.instance(task.instance)?;
        let scope = self
            .scheduler
            .tasks
            .get(&task.task)
            .filter(|record| record.scope.instance == task.instance)
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::InvalidHandle, "debug task retired")
            })?
            .scope;
        self.check_debug_call_fifo(scope)?;
        if self
            .scheduler
            .active
            .get(&scope.owner.owner)
            .is_some_and(|active| *active != task.task)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "another invocation owns this Owner's active synchronous segment",
            ));
        }
        if !self.scheduler.active.contains_key(&scope.owner.owner)
            && let Some(queue) = self.scheduler.ready.get(&scope.owner.owner)
            && queue.iter().any(|work| work.task == task.task)
            && queue.front().is_none_or(|work| work.task != task.task)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "debugging cannot reorder the Owner FIFO",
            ));
        }
        self.debug.generation = self.debug.generation.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "debug generation exhausted")
        })?;
        self.debug.host_generation = host_generation;
        self.debug.permits.clear();
        self.debug.pending_effect = None;
        let record = self.scheduler.tasks.get_mut(&task.task).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::InvalidHandle, "debug task retired")
        })?;
        if record.vm.debug_pause().is_none() {
            record
                .vm
                .debug_request_pause()
                .map_err(|m| RuntimeError::new(RuntimeErrorKind::Protocol, m))?;
        }
        self.debug.selected = Some(DebugSelection {
            scope,
            core_pause: record.vm.debug_pause().map(|pause| pause.generation),
            advancing: record.vm.debug_pause().is_none(),
        });
        self.state = RunState::Paused;
        self.debug_lease()
    }
    pub fn debug_frames(
        &self,
        lease: &DebugTaskLease,
        limits: DebugSnapshotLimits,
    ) -> RuntimeResult<InvocationDebugSnapshot> {
        self.validate_debug_lease(lease)?;
        if limits.frames == 0
            || limits.frames > 64
            || limits.values == 0
            || limits.values > 4096
            || limits.bytes == 0
            || limits.bytes > 1024 * 1024
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "debug snapshot request exceeds explicit limits",
            ));
        }
        let pause = lease.core_pause_generation.ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "invocation has not reached a stable debug boundary",
            )
        })?;
        self.scheduler.tasks[&lease.scope.task]
            .vm
            .debug_snapshot(pause, limits)
            .map_err(|m| RuntimeError::new(RuntimeErrorKind::InvalidHandle, m))
    }
    /// Validate a client-selected frame against the exact paused invocation, never evaluate it.
    pub fn debug_frame(
        &self,
        lease: &DebugFrameLease,
        limits: DebugSnapshotLimits,
    ) -> RuntimeResult<DebugFrameSnapshot> {
        let snapshot = self.debug_frames(&lease.task, limits)?;
        snapshot
            .frames
            .into_iter()
            .find(|frame| frame.frame == lease.frame)
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "debug frame is stale, foreign, or outside the requested bounded snapshot",
                )
            })
    }
    pub fn debug_control(
        &mut self,
        lease: &DebugTaskLease,
        command: DebugCommand,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<DebugAdvanceReport> {
        self.debug_control_request(lease, command, None, host)
    }
    /// Select the mode for one paused invocation request without installing an
    /// instance override or changing source-policy inheritance. Steps require an
    /// actual pause; use debug_pause/debug_advance to acquire one first.
    pub fn debug_control_with_granularity(
        &mut self,
        lease: &DebugTaskLease,
        command: DebugCommand,
        granularity: DebugGranularity,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<DebugAdvanceReport> {
        self.debug_control_request(lease, command, Some(granularity), host)
    }
    fn debug_control_request(
        &mut self,
        lease: &DebugTaskLease,
        command: DebugCommand,
        granularity: Option<DebugGranularity>,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<DebugAdvanceReport> {
        self.validate_debug_lease(lease)?;
        if !self.debug.permits.is_empty() || self.debug.installing.is_some() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "finish or reject the exact pending installation before continuing",
            ));
        }
        if command == DebugCommand::Cancel {
            self.retain_debug_task_cancellation(lease.scope.task);
            self.finish_public_vm(
                lease.scope.task,
                Err("debug-selected callee cancelled".into()),
            );
            self.cancel_runtime_task(lease.scope.task, host);
            return Ok(DebugAdvanceReport {
                lease: None,
                state: DebugTargetState::Cancelled,
                steps: 0,
                install: None,
            });
        }
        self.prepare_cross_debug_command(lease.scope, command, granularity)?;
        if command == DebugCommand::Continue {
            self.resume_parked_debug_calls()?;
        }
        let record = self.scheduler.tasks.get_mut(&lease.scope.task).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::InvalidHandle, "debug task retired")
        })?;
        if let Some(pause) = record.vm.debug_pause() {
            let generation = pause.generation;
            match granularity {
                Some(granularity) => {
                    record
                        .vm
                        .debug_resume_with_granularity(generation, command, granularity)
                }
                None => record.vm.debug_resume(generation, command),
            }
            .map_err(|m| RuntimeError::new(RuntimeErrorKind::InvalidHandle, m))?;
        } else if (granularity.is_some() && command != DebugCommand::Continue)
            || (!matches!(command, DebugCommand::PauseNext | DebugCommand::Continue)
                && !matches!(record.vm.state(), InvocationState::Suspended(_)))
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "wait for the requested boundary before selecting another step command",
            ));
        }
        self.debug.generation = self.debug.generation.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "debug generation exhausted")
        })?;
        if command == DebugCommand::Continue {
            self.clear_debug_selection();
            self.state = RunState::Running;
            return Ok(DebugAdvanceReport {
                lease: None,
                state: DebugTargetState::Active,
                steps: 0,
                install: None,
            });
        }
        let selected = self.selected_debug_mut()?;
        selected.core_pause = None;
        selected.advancing = true;
        let fresh = self.debug_lease()?;
        self.debug_advance(&fresh, host)
    }
    /// One ordinary VM CPU slice of only the selected task. It never advances the run clock.
    pub fn debug_advance(
        &mut self,
        lease: &DebugTaskLease,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<DebugAdvanceReport> {
        self.validate_debug_lease(lease)?;
        if self.debug.installing.is_some() || !self.debug.permits.is_empty() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "selected effect is awaiting installation",
            ));
        }
        let id = lease.scope.task;
        let owner = lease.scope.owner.owner;
        if self
            .scheduler
            .active
            .get(&owner)
            .is_some_and(|active| *active != id)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "Owner synchronous segment belongs to another task",
            ));
        }
        let service_ticket = self
            .scheduler
            .tasks
            .get(&id)
            .and_then(|task| match task.vm.state() {
                InvocationState::Suspended(Suspension::HostTask { ticket }) => Some(*ticket),
                _ => None,
            });
        if let Some(ticket) = service_ticket {
            self.flush_debug_service_reply(lease.scope, ticket)?;
        }
        self.check_debug_call_fifo(lease.scope)?;
        let resume = self
            .take_debug_call_work(lease.scope)
            .map(|work| work.resume);
        if let Some(Some(payload)) = &resume
            && let Err(error) = self.validate_resume_references(lease.scope.instance, payload)
        {
            self.retain_debug_task_failure(id, &error.message);
            self.finish_public_vm(id, Err(error.to_string()));
            self.cancel_runtime_task(id, host);
            self.diagnose(error.clone());
            return Err(error);
        }
        let mut task = self.scheduler.tasks.remove(&id).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::InvalidHandle, "debug task retired")
        })?;
        if let Some(Some(payload)) = resume {
            if let Err(message) = task.vm.resume(payload.clone()) {
                let mut error = RuntimeError::new(RuntimeErrorKind::Protocol, message.clone());
                error.scope = Some(Box::new(task.scope));
                error.source = task.vm.source_location().map(Box::new);
                error.library_error = task.vm.library_error().cloned().map(Box::new);
                self.diagnose(error.clone());
                self.scheduler.tasks.insert(id, task);
                self.retain_debug_task_failure(id, &message);
                self.finish_public_vm(id, Err(message));
                self.cancel_runtime_task(id, host);
                return Err(error);
            }
            self.consume_sync_receipt(task.scope, &payload);
        }
        if matches!(task.vm.state(), InvocationState::Suspended(_)) {
            let ticket = match task.vm.state() {
                InvocationState::Suspended(Suspension::HostTask { ticket }) => Some(*ticket),
                _ => None,
            };
            self.scheduler.tasks.insert(id, task);
            if let Some(ticket) = ticket
                && let Some(report) = self.transfer_sync_debug_call(lease.scope, ticket, 0)?
            {
                return Ok(report);
            }
            let mut task = self.scheduler.tasks.remove(&id).ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::InvalidHandle, "debug task retired")
            })?;
            if task.vm.debug_pause().is_none()
                && let Err(message) = task.vm.debug_request_pause()
            {
                self.scheduler.tasks.insert(id, task);
                return Err(RuntimeError::new(RuntimeErrorKind::Protocol, message));
            }
            let core_pause = task.vm.debug_pause().map(|pause| pause.generation);
            self.scheduler.tasks.insert(id, task);
            let selected = self.selected_debug_mut()?;
            selected.core_pause = core_pause;
            selected.advancing = false;
            return Ok(DebugAdvanceReport {
                lease: Some(self.debug_lease()?),
                state: DebugTargetState::Waiting,
                steps: 0,
                install: None,
            });
        }
        if let Some(pause) = task.vm.debug_pause().cloned() {
            self.scheduler.tasks.insert(id, task);
            let selected = self.selected_debug_mut()?;
            selected.core_pause = Some(pause.generation);
            selected.advancing = false;
            return Ok(DebugAdvanceReport {
                lease: Some(self.debug_lease()?),
                state: DebugTargetState::Paused,
                steps: 0,
                install: None,
            });
        }
        if self
            .live_bytes()
            .saturating_add(task.vm.retained_bytes())
            .saturating_add(std::mem::size_of::<InstallRecord>())
            > self.limits.live_bytes
        {
            self.scheduler.tasks.insert(id, task);
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "debug effect receipt reservation exceeds run capacity",
            ));
        }
        self.scheduler.active.insert(owner, id);
        self.debug.stepping = Some(task.scope);
        let before = self.live_bytes().saturating_add(task.vm.retained_bytes());
        self.inflight_allocation = Some((task.scope, task.vm.retained_bytes()));
        let slice = self.limits.owner_slice_steps.min(u32::MAX as usize) as u32;
        let entered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            host.debug_step_enter(&task.scope)
        }));
        let enter_error = match entered {
            Ok(Ok(())) => None,
            Ok(Err(message)) => Some(message),
            Err(_) => Some("selected debug Host entry panicked".into()),
        };
        if let Some(message) = enter_error {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                host.debug_step_leave(&task.scope)
            }));
            self.inflight_allocation = None;
            self.debug.stepping = None;
            self.scheduler.tasks.insert(id, task);
            return Err(RuntimeError::new(RuntimeErrorKind::Host, message));
        }
        let stepped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut bridge = crate::bridge::RuntimeHost {
                session: self,
                dispatcher: host,
            };
            task.vm.step(&mut bridge, slice)
        }));
        let left = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            host.debug_step_leave(&task.scope)
        }));
        let stepped = if left.is_err() {
            Err(Box::new(()) as Box<dyn std::any::Any + Send>)
        } else {
            stepped
        };
        let mut result = match stepped {
            Ok(result) => result,
            Err(_) => {
                // Capture and cancellation share the terminal path below. Retrying
                // cancellation here and again after a panic could replay Host cleanup.
                StepResult{state:InvocationState::Faulted("selected debug Host effect panicked; inspect pending work before continuing".into()),steps_consumed:0}
            }
        };
        self.inflight_allocation = None;
        self.debug.stepping = None;
        let after = self.live_bytes().saturating_add(task.vm.retained_bytes());
        if after > self.limits.live_bytes
            || after.saturating_sub(before) > self.limits.allocation_bytes_per_tick
        {
            result.state =
                InvocationState::Faulted("debug slice allocation exceeded run budget".into());
        }
        let steps = u64::from(result.steps_consumed);
        let state = match &result.state {
            InvocationState::DebugPaused(pause) => {
                let selected = self.selected_debug_mut()?;
                selected.core_pause = Some(pause.generation);
                selected.advancing = false;
                DebugTargetState::Paused
            }
            InvocationState::Ready | InvocationState::Yielded => DebugTargetState::Yielded,
            InvocationState::Suspended(reason) => {
                self.scheduler.active.remove(&owner);
                let synchronous = matches!(reason, Suspension::HostTask { ticket }
                    if self.public.sync_receipts.get(ticket) == Some(&task.scope));
                if !synchronous {
                    task.vm
                        .debug_request_pause()
                        .map_err(|m| RuntimeError::new(RuntimeErrorKind::Protocol, m))?;
                }
                let core_pause = task.vm.debug_pause().map(|pause| pause.generation);
                self.selected_debug_mut()?.core_pause = core_pause;
                if let Err(error) = self.register_suspension(id, &task, reason.clone()) {
                    self.retain_debug_terminal(
                        &task,
                        DebugTargetState::Faulted,
                        Some(&error.message),
                    );
                    self.scheduler.tasks.insert(id, task);
                    self.cancel_runtime_task(id, host);
                    return Err(error);
                }
                self.selected_debug_mut()?.advancing = false;
                DebugTargetState::Waiting
            }
            InvocationState::Completed(values) => {
                self.library_observations.retire_task(id);
                self.retain_debug_terminal(&task, DebugTargetState::Completed, None);
                self.scheduler.active.remove(&owner);
                let return_step = self.debug.cross_steps.remove(&id);
                if !self.finish_public_vm(id, Ok(values.clone())) {
                    if self.scheduler.completed.len() == self.limits.diagnostics {
                        self.scheduler.completed.pop_front();
                    }
                    let bytes = crate::events::values_bytes(values)?;
                    while self.live_bytes().saturating_add(bytes) > self.limits.live_bytes
                        && !self.scheduler.completed.is_empty()
                    {
                        self.scheduler.completed.pop_front();
                    }
                    if self.live_bytes().saturating_add(bytes) > self.limits.live_bytes {
                        self.clear_debug_selection();
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::Budget,
                            "debug completion cannot fit bounded result storage",
                        ));
                    }
                    self.scheduler.completed.push_back(
                        crate::scheduler::TaskCompletion {
                            scope: task.scope,
                            values: values.clone(),
                        },
                        bytes,
                    );
                }
                if let Some(return_step) = return_step
                    && let Some(report) = self.restore_sync_debug_caller(return_step, steps)?
                {
                    return Ok(report);
                }
                self.clear_debug_selection();
                return Ok(DebugAdvanceReport {
                    lease: None,
                    state: DebugTargetState::Completed,
                    steps,
                    install: None,
                });
            }
            InvocationState::Cancelled => {
                self.library_observations.retire_task(id);
                self.retain_debug_terminal(&task, DebugTargetState::Cancelled, None);
                self.scheduler.active.remove(&owner);
                self.finish_public_vm(id, Err("selected task cancelled".into()));
                self.clear_debug_selection();
                return Ok(DebugAdvanceReport {
                    lease: None,
                    state: DebugTargetState::Cancelled,
                    steps,
                    install: None,
                });
            }
            InvocationState::Faulted(message) => {
                self.library_observations.retire_task(id);
                self.retain_debug_terminal(&task, DebugTargetState::Faulted, Some(message));
                self.scheduler.active.remove(&owner);
                let return_step = self.debug.cross_steps.remove(&id);
                self.finish_public_vm(id, Err(message.clone()));
                let mut error = RuntimeError::new(RuntimeErrorKind::Host, message.clone());
                error.scope = Some(Box::new(task.scope));
                error.source = task.vm.source_location().map(Box::new);
                error.library_error = task.vm.library_error().cloned().map(Box::new);
                self.diagnose(error);
                {
                    let mut bridge = crate::bridge::RuntimeHost {
                        session: self,
                        dispatcher: host,
                    };
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        task.vm.cancel(&mut bridge);
                    }));
                }
                if let Some(return_step) = return_step
                    && let Some(report) = self.restore_sync_debug_caller(return_step, steps)?
                {
                    return Ok(report);
                }
                self.clear_debug_selection();
                return Ok(DebugAdvanceReport {
                    lease: None,
                    state: DebugTargetState::Faulted,
                    steps,
                    install: None,
                });
            }
        };
        let install = task.vm.debug_install_identity().cloned();
        let immediate = match task.vm.state() {
            InvocationState::Suspended(Suspension::HostTask { ticket }) => Some(*ticket),
            _ => None,
        };
        self.scheduler.tasks.insert(id, task);
        if let Some(ticket) = immediate {
            self.finish_preparing_public_receipt(ticket);
            if let Some(report) = self.transfer_sync_debug_call(lease.scope, ticket, steps)? {
                return Ok(report);
            }
        }
        self.debug.generation = self.debug.generation.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "debug generation exhausted")
        })?;
        let fresh = self.debug_lease()?;
        let permit = install
            .map(|identity| self.issue_debug_install(&fresh, identity))
            .transpose()?;
        Ok(DebugAdvanceReport {
            lease: Some(fresh),
            state,
            steps,
            install: permit,
        })
    }
    fn issue_debug_install(
        &mut self,
        lease: &DebugTaskLease,
        identity: DebugInstallIdentity,
    ) -> RuntimeResult<DebugInstallPermit> {
        self.validate_debug_lease(lease)?;
        if identity.scope != lease.scope
            || identity.call.invocation != lease.scope.invocation
            || identity
                .ticket
                .is_some_and(|ticket| ticket.instance != lease.scope.instance)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "debug install identity differs from actual selected effect",
            ));
        }
        let id = cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
        self.debug.permits.insert(
            id,
            InstallRecord {
                lease: lease.clone(),
                identity: identity.clone(),
            },
        );
        Ok(DebugInstallPermit {
            id,
            lease: lease.clone(),
            identity,
        })
    }
    /// True only while the exact consumed sealed installation permit is executing.
    pub fn debug_is_installing(&self, identity: &DebugInstallIdentity) -> bool {
        self.state == RunState::Paused
            && self
                .debug
                .installing
                .as_ref()
                .is_some_and(|record| record.identity == *identity)
    }
    pub fn with_debug_install<T>(
        &mut self,
        permit: DebugInstallPermit,
        install: impl FnOnce(&mut Self) -> RuntimeResult<T>,
    ) -> RuntimeResult<T> {
        self.validate_debug_lease(&permit.lease)?;
        let record = self.debug.permits.remove(&permit.id).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "debug installation permit expired or consumed",
            )
        })?;
        if record.lease != permit.lease
            || record.identity != permit.identity
            || self.debug.installing.is_some()
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "debug installation permit identity mismatch",
            ));
        }
        self.debug.installing = Some(record.clone());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| install(self)));
        if matches!(&result, Ok(Ok(_))) {
            if let Some(task) = self
                .scheduler
                .tasks
                .get_mut(&record.identity.scope.task)
                .filter(|task| task.scope == record.identity.scope)
                && let Err(message) = task.vm.debug_ack_install(&record.identity)
            {
                self.debug.installing = None;
                return Err(RuntimeError::new(RuntimeErrorKind::InvalidHandle, message));
            }
        } else if result.is_err() {
            // A panicking adapter has no certain installation outcome: retire the continuation,
            // retain the external diagnostic, and never replay the accepted effect.
            self.report_host_install_failure(
                record.identity.scope,
                "debug installation panicked; its external outcome requires inspection".into(),
            )
            .ok();
        } else if let Ok(Err(error)) = &result {
            let scope = record.identity.scope;
            self.scheduler
                .tasks
                .get_mut(&scope.task)
                .filter(|task| task.scope == scope)
                .map(|task| task.vm.debug_ack_install(&record.identity));
            self.report_host_install_failure(scope, error.message.clone())
                .ok();
        }
        self.debug.installing = None;
        if !matches!(
            self.state,
            RunState::Stopped | RunState::Faulted | RunState::Completed
        ) {
            self.state = RunState::Paused;
        }
        match result {
            Ok(value) => value,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }
    pub fn debug_variables(
        &self,
        lease: &DebugTaskLease,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> RuntimeResult<DebugVariablePage> {
        self.validate_debug_lease(lease)?;
        let (values, next_offset, bytes) =
            self.debug_instance_variables(lease.scope.instance, offset, limit, max_bytes)?;
        Ok(DebugVariablePage {
            lease: lease.clone(),
            values,
            next_offset,
            bytes,
        })
    }

    /// Read the current instance between invocations. This never reads retained fault data
    /// or supplies a task lease for frame, watch or control operations.
    pub fn debug_instance_variables(
        &self,
        instance: InstanceHandle,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> RuntimeResult<(Vec<DebugVariableRow>, Option<usize>, usize)> {
        if limit == 0 || limit > 256 || max_bytes == 0 || max_bytes > 1024 * 1024 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "private debug variable query exceeds limits",
            ));
        }
        let record = self.instance(instance)?;
        let mut bytes = 0usize;
        let mut values = Vec::new();
        for (id, value) in record.variables.iter().skip(offset).take(limit) {
            let size = crate::events::value_bytes(value)?;
            let available = bytes.checked_add(size).is_some_and(|sum| sum <= max_bytes);
            if available {
                bytes += size;
            }
            values.push(DebugVariableRow {
                id: *id,
                ty: record.program.variables[id].0.clone(),
                value: available.then(|| value.clone()),
                truncated: !available,
            });
        }
        let next = offset.saturating_add(values.len());
        Ok((
            values,
            (next < record.variables.len()).then_some(next),
            bytes,
        ))
    }
}
#[derive(Clone, Debug)]
pub struct DebugVariableRow {
    pub id: blueprint_definition::VariableId,
    pub ty: ValueType,
    pub value: Option<Value>,
    pub truncated: bool,
}
#[derive(Clone, Debug)]
pub struct DebugVariablePage {
    pub lease: DebugTaskLease,
    pub values: Vec<DebugVariableRow>,
    pub next_offset: Option<usize>,
    pub bytes: usize,
}
