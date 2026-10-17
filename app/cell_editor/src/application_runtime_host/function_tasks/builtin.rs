//! Audited builtin Tasks share the original HostTask slot/continuation limits.
//! Begin queues only arguments; Runtime signs the suspended call before factory.
use super::*;
use crate::{builtin_function_libraries::diagnostic, library_diagnostics::BuiltinAdvanceBudget};
use cell_blueprint_function::task::{
    NativeTask, NativeTaskPoll, TaskCancellation, TaskLimits, TaskObservationKind,
};
use cell_runtime::{LibraryObservation, LibraryObservationKind, LibraryObservationPermit};

pub(in crate::application_runtime_host) struct Candidate {
    pub(in crate::application_runtime_host) ticket: HostTaskHandle,
    pub(in crate::application_runtime_host) permit: Arc<LibraryObservationPermit>,
    pub(in crate::application_runtime_host) observation: LibraryObservation,
}
pub(in crate::application_runtime_host) struct Finished {
    pub(in crate::application_runtime_host) scope: InvocationScope,
    pub(in crate::application_runtime_host) call: EffectCallId,
    pub(in crate::application_runtime_host) failure: Option<LibraryCallErrorKind>,
}
struct BuiltinPending {
    scope: InvocationScope,
    call: EffectCallId,
    binding: CompiledLibraryCall,
    arguments: Option<CallArguments>,
    permit: Option<Arc<LibraryObservationPermit>>,
    task: Option<NativeTask>,
    cancellation: TaskCancellation,
    completed: Option<Completion>,
}
#[derive(Default)]
pub(super) struct BuiltinTasks {
    pending: BTreeMap<HostTaskHandle, BuiltinPending>,
    cursor: Option<HostTaskHandle>,
}
fn failure(kind: LibraryCallErrorKind, code: &str, message: &str) -> LibraryCallError {
    LibraryCallError::new(kind, &format!("cell.builtin.{code}"), message)
}
impl BuiltinTasks {
    pub(super) fn len(&self) -> usize {
        self.pending.len()
    }
    pub(super) fn has_call(&self, scope: &InvocationScope, call: &EffectCallId) -> bool {
        self.pending
            .values()
            .any(|pending| pending.scope == *scope && pending.call == *call)
    }
    fn call(&self, scope: &InvocationScope, ticket: HostTaskHandle) -> Option<&EffectCallId> {
        self.pending
            .get(&ticket)
            .filter(|pending| pending.scope == *scope)
            .map(|pending| &pending.call)
    }
    pub(super) fn has_work(&self) -> bool {
        self.pending
            .values()
            .any(|pending| pending.completed.is_none())
    }
    fn queue(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        let mut inputs = BTreeMap::new();
        for (id, value) in binding.validate_inputs(arguments, 64 * 1024)? {
            let port = binding
                .inputs()
                .get(&id)
                .ok_or_else(LibraryCallError::unavailable)?;
            inputs.insert(port.key.clone(), scalar_from_value(value)?);
        }
        let mut parameters = BTreeMap::new();
        for parameter in &binding.spec().parameters {
            let id = derive_parameter_id(
                binding.reference().identity.library.namespace,
                &binding.spec().id,
                &parameter.key,
            )
            .map_err(|_| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "parameter",
                    "invalid builtin parameter identity",
                )
            })?;
            parameters.insert(parameter.key.clone(), binding.scalar_parameter(&id)?);
        }
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.pending.insert(
            ticket,
            BuiltinPending {
                scope: *scope,
                call: call.clone(),
                binding: binding.clone(),
                arguments: Some(CallArguments { inputs, parameters }),
                permit: None,
                task: None,
                cancellation: TaskCancellation::new(),
                completed: None,
            },
        );
        Ok(ticket)
    }
    pub(super) fn queued(&self) -> Vec<HostTaskHandle> {
        self.pending
            .iter()
            .filter_map(|(ticket, p)| {
                (p.permit.is_none() && p.completed.is_none()).then_some(*ticket)
            })
            .collect()
    }
    fn active_permits(&self) -> Vec<(HostTaskHandle, Arc<LibraryObservationPermit>)> {
        self.pending
            .iter()
            .filter_map(|(ticket, pending)| {
                (pending.completed.is_none() && pending.task.is_some())
                    .then(|| {
                        pending
                            .permit
                            .as_ref()
                            .map(|permit| (*ticket, permit.clone()))
                    })
                    .flatten()
            })
            .collect()
    }
    pub(super) fn start(
        &mut self,
        ticket: HostTaskHandle,
        permit: LibraryObservationPermit,
        budget: &mut BuiltinAdvanceBudget,
    ) {
        let Some(pending) = self.pending.get_mut(&ticket) else {
            return;
        };
        if pending.permit.is_some() || pending.completed.is_some() {
            return;
        }
        if permit.ticket() != ticket || permit.scope() != pending.scope {
            pending.completed = Some(Err(failure(
                LibraryCallErrorKind::Protocol,
                "permit",
                "Runtime permit differs from queued builtin",
            )));
            return;
        }
        // Preparing a Runtime permit is a pure authorization read. If that
        // read used the remaining window, leave the untouched queued call for
        // the next advance; no guest factory has run and no input was moved.
        if budget.work_allowance() == 0 {
            return;
        }
        pending.permit = Some(Arc::new(permit));
        let arguments = pending
            .arguments
            .take()
            .expect("queued builtin owns its inputs once");
        match diagnostic::registered().start_task_exact(
            pending.binding.reference(),
            arguments,
            &diagnostic::capabilities(),
            TaskLimits::default(),
            pending.cancellation.clone(),
        ) {
            Ok(task) => pending.task = Some(task),
            Err(error) => {
                pending.completed = Some(Err(crate::builtin_function_libraries::sdk_error(error)))
            }
        }
    }
    pub(super) fn fail(&mut self, ticket: HostTaskHandle, error: LibraryCallError) {
        if let Some(pending) = self.pending.get_mut(&ticket) {
            pending.cancellation.cancel();
            pending.task.take();
            pending.arguments.take();
            pending.completed = Some(Err(error));
        }
    }
    pub(super) fn failed(&self, ticket: HostTaskHandle) -> bool {
        self.pending
            .get(&ticket)
            .is_none_or(|pending| matches!(pending.completed, Some(Err(_))))
    }
    fn take_candidates(
        ticket: HostTaskHandle,
        pending: &mut BuiltinPending,
        out: &mut Vec<Candidate>,
    ) {
        let (Some(task), Some(permit)) = (&mut pending.task, &pending.permit) else {
            return;
        };
        for event in task.drain_observations() {
            let sequence = event.sequence();
            let kind = match event.into_kind() {
                TaskObservationKind::Log { message } => LibraryObservationKind::Log { message },
                TaskObservationKind::Progress {
                    label,
                    completed,
                    total,
                } => LibraryObservationKind::Progress {
                    label,
                    completed,
                    total,
                },
            };
            out.push(Candidate {
                ticket,
                permit: permit.clone(),
                observation: LibraryObservation { sequence, kind },
            });
        }
    }
    pub(super) fn poll(&mut self, budget: &mut BuiltinAdvanceBudget) -> Vec<Candidate> {
        let mut out = Vec::new();
        // Factory diagnostics also have to cross Runtime, even when the setup
        // consumed the soft time allowance for this advance.
        for (ticket, pending) in &mut self.pending {
            Self::take_candidates(*ticket, pending, &mut out);
        }
        let mut idle = 0;
        while idle < self.pending.len() {
            let next = self
                .pending
                .keys()
                .copied()
                .find(|ticket| self.cursor.is_none_or(|cursor| *ticket > cursor))
                .or_else(|| self.pending.keys().next().copied());
            let Some(ticket) = next else {
                break;
            };
            self.cursor = Some(ticket);
            let pending = self
                .pending
                .get_mut(&ticket)
                .expect("selected pending Task");
            if pending.completed.is_some() || pending.task.is_none() {
                idle += 1;
                continue;
            }
            let allowance = budget.work_allowance();
            if allowance == 0 {
                break;
            }
            let polled = pending.task.as_mut().unwrap().poll(allowance);
            let (units, result) = match polled {
                NativeTaskPoll::Pending { work_units } => (work_units, None),
                NativeTaskPoll::Ready { work_units, result } => (work_units, Some(result)),
                NativeTaskPoll::Consumed => (
                    0,
                    Some(Err(cell_blueprint_function::NodeError::invalid_output(
                        "builtin Task result was already consumed",
                    ))),
                ),
            };
            Self::take_candidates(ticket, pending, &mut out);
            if units > allowance || !budget.consume(units) {
                pending.completed = Some(Err(failure(
                    LibraryCallErrorKind::Budget,
                    "slice",
                    "builtin exceeded its assigned work allowance",
                )));
                pending.cancellation.cancel();
                pending.task.take();
                break;
            }
            if let Some(result) = result {
                pending.completed = Some(
                    result
                        .map_err(crate::builtin_function_libraries::sdk_error)
                        .and_then(|outputs| super::outputs(&pending.binding, outputs)),
                );
            } else if units == 0 {
                pending.completed = Some(Err(failure(
                    LibraryCallErrorKind::Protocol,
                    "no_progress",
                    "builtin returned Pending without consuming permitted work",
                )));
            }
            idle = 0;
        }
        out
    }
    pub(super) fn drain(&mut self, session: &mut RunSession) -> Result<Vec<Finished>, String> {
        let mut done = Vec::new();
        let mut removed = Vec::new();
        for (ticket, pending) in &mut self.pending {
            if session
                .validate_handle(RuntimeHandle::Instance(ticket.instance))
                .is_err()
            {
                pending.cancellation.cancel();
                removed.push(*ticket);
                continue;
            }
            let Some(result) = &mut pending.completed else {
                continue;
            };
            let limits = session.limits();
            if completion_bytes(result) > limits.event_bytes
                || completion_bytes(result) > limits.live_bytes
            {
                *result = Err(failure(
                    LibraryCallErrorKind::Budget,
                    "completion",
                    "builtin completion exceeds this Run's value budget",
                ));
            }
            if completion_bytes(result) > limits.event_bytes
                || completion_bytes(result) > limits.live_bytes
            {
                return Err("Run cannot admit even a bounded builtin failure".into());
            }
            match session.complete_library_task_with_outcome(*ticket, result.clone()) {
                Ok(outcome) => {
                    done.push(Finished {
                        scope: pending.scope,
                        call: pending.call.clone(),
                        failure: outcome.error_kind,
                    });
                    removed.push(*ticket);
                }
                Err(error) if error.kind == RuntimeErrorKind::Budget => {}
                Err(error) if error.kind == RuntimeErrorKind::InvalidHandle => {
                    removed.push(*ticket);
                }
                Err(error) => return Err(format!("builtin completion admission failed: {error}")),
            }
        }
        for ticket in removed {
            self.remove(ticket);
        }
        Ok(done)
    }
    pub(super) fn remove(&mut self, ticket: HostTaskHandle) -> bool {
        if let Some(pending) = self.pending.remove(&ticket) {
            pending.cancellation.cancel();
            true
        } else {
            false
        }
    }
    pub(super) fn cancel(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) -> bool {
        if self
            .pending
            .get(&ticket)
            .is_some_and(|pending| pending.scope == *scope)
        {
            self.remove(ticket)
        } else {
            false
        }
    }
    pub(super) fn retire_owner(&mut self, owner: OwnerHandle) -> usize {
        let tickets: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(ticket, p)| (p.scope.owner == owner).then_some(*ticket))
            .collect();
        for ticket in &tickets {
            self.remove(*ticket);
        }
        tickets.len()
    }
    pub(super) fn revoke(&mut self) {
        let tickets: Vec<_> = self.pending.keys().copied().collect();
        for ticket in tickets {
            self.fail(
                ticket,
                failure(
                    LibraryCallErrorKind::Permission,
                    "diagnostic_revoked",
                    "diagnostic capability was revoked for this Run",
                ),
            );
        }
    }
    pub(super) fn close(&mut self) {
        for pending in self.pending.values() {
            pending.cancellation.cancel();
        }
        self.pending.clear();
        self.cursor = None;
    }
}
impl FunctionTaskHost {
    pub(in crate::application_runtime_host) fn builtin_call(
        &self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
    ) -> Option<&EffectCallId> {
        self.builtin.call(scope, ticket).or_else(|| {
            self.pending
                .get(&ticket)
                .filter(|p| p.scope == *scope && p.progress.is_some())
                .map(|p| &p.call)
        })
    }
    pub(in crate::application_runtime_host) fn begin_builtin(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        scope.validate().map_err(|_| {
            failure(
                LibraryCallErrorKind::Protocol,
                "scope",
                "invalid builtin scope",
            )
        })?;
        if call.invocation != scope.invocation || call.node.len() > 1024 || !binding.is_task() {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "scope",
                "builtin Task call identity differs",
            ));
        }
        if self.state != RunState::Running && self.debug_scope != Some(*scope) {
            return Err(failure(
                LibraryCallErrorKind::Permission,
                "paused",
                "builtin begin requires Running or the exact debug effect",
            ));
        }
        if self.len() >= TASK_LIMIT || self.retained > RETAINED_LIMIT - RESULT_RESERVATION {
            return Err(failure(
                LibraryCallErrorKind::Budget,
                "staging",
                "shared function Task slots are full",
            ));
        }
        if binding.retained_bytes() > 64 * 1024 || binding.parameter_bytes() > 64 * 1024 {
            return Err(failure(
                LibraryCallErrorKind::Budget,
                "contract",
                "builtin Task copied contract exceeds slot budget",
            ));
        }
        if self.builtin.has_call(scope, call)
            || self.public_number.has_call(scope, call)
            || self
                .pending
                .values()
                .any(|p| p.scope == *scope && p.call == *call)
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "duplicate",
                "call already owns a function Task",
            ));
        }
        let ticket = self.builtin.queue(scope, call, binding, arguments)?;
        self.retained += RESULT_RESERVATION;
        self.notify_progress();
        Ok(ticket)
    }
    pub(in crate::application_runtime_host) fn queued_builtins(&self) -> Vec<HostTaskHandle> {
        self.builtin.queued()
    }
    pub(in crate::application_runtime_host) fn active_builtin_permits(
        &self,
    ) -> Vec<(HostTaskHandle, Arc<LibraryObservationPermit>)> {
        self.builtin.active_permits()
    }
    pub(in crate::application_runtime_host) fn start_builtin(
        &mut self,
        ticket: HostTaskHandle,
        permit: LibraryObservationPermit,
        budget: &mut BuiltinAdvanceBudget,
    ) {
        self.builtin.start(ticket, permit, budget);
    }
    pub(in crate::application_runtime_host) fn fail_builtin(
        &mut self,
        ticket: HostTaskHandle,
        error: LibraryCallError,
    ) {
        self.builtin.fail(ticket, error);
    }
    pub(in crate::application_runtime_host) fn builtin_failed(
        &self,
        ticket: HostTaskHandle,
    ) -> bool {
        self.builtin.failed(ticket)
    }
    pub(in crate::application_runtime_host) fn poll_builtins(
        &mut self,
        budget: &mut BuiltinAdvanceBudget,
    ) -> Vec<Candidate> {
        self.builtin.poll(budget)
    }
    pub(in crate::application_runtime_host) fn drain_builtins(
        &mut self,
        session: &mut RunSession,
    ) -> Result<Vec<Finished>, String> {
        let before = self.builtin.len();
        let done = self.builtin.drain(session)?;
        self.retained -= (before - self.builtin.len()) * RESULT_RESERVATION;
        Ok(done)
    }
    pub(in crate::application_runtime_host) fn builtin_work_ready(&self) -> bool {
        self.state == RunState::Running && (self.builtin.has_work() || self.public_number.len() > 0)
    }
    pub(in crate::application_runtime_host) fn has_pending_builtins(&self) -> bool {
        self.builtin.len() > 0
            || self.public_number.len() > 0
            || self
                .pending
                .values()
                .any(|p| p.number.is_some() || p.animator.is_some())
    }
    pub(in crate::application_runtime_host) fn revoke_builtins(&mut self) {
        self.builtin.revoke();
        self.notify_progress();
    }
    #[cfg(test)]
    pub(in crate::application_runtime_host) fn assert_builtin_factory_state_for_test(
        &mut self,
        ticket: HostTaskHandle,
        started: bool,
    ) {
        let pending = self.builtin.pending.get_mut(&ticket).unwrap();
        assert_eq!(pending.task.is_some(), started);
        assert_eq!(pending.permit.is_some(), started);
        assert_eq!(pending.arguments.is_none(), started);
        assert!(pending.completed.is_none());
        if started {
            let starts = pending
                .task
                .as_mut()
                .unwrap()
                .drain_observations()
                .into_iter()
                .filter(|event| {
                    matches!(event.kind(),
                        TaskObservationKind::Log { message } if message == "开始 SHA-256 迭代任务"
                    )
                })
                .count();
            assert_eq!(starts, 1, "actual SDK factory must run exactly once");
        }
    }
}

#[cfg(test)]
mod work_admission_tests {
    use super::*;
    #[test]
    fn empty_builtin_poll_does_not_anchor_work_window() {
        let mut budget = BuiltinAdvanceBudget::default();
        budget.begin();
        let mut tasks = BuiltinTasks::default();
        assert!(tasks.poll(&mut budget).is_empty());
        assert!(budget.work_anchor_for_test().is_none());
    }
}
