//! Real SDK factory/poll -> Runtime original-target FIFO -> typed ack -> SDK Ready.
//! This driver never owns a RunSession and is entered only by the outer drain.
use super::*;
use crate::builtin_function_libraries::{sdk_error, ui_public_property};
use crate::library_diagnostics::BuiltinAdvanceBudget;
use cell_blueprint_function::task::{
    NativeTask, NativeTaskPoll, PublicNumberWriteFailure, TaskCancellation, TaskLimits,
};
use cell_runtime::{HostDispatcher, LibraryPublicNumberTaskPermit};

struct PendingNumber {
    scope: InvocationScope,
    call: EffectCallId,
    binding: CompiledLibraryCall,
    arguments: Option<CallArguments>,
    cancellation: TaskCancellation,
    task: Option<NativeTask>,
    permit: Option<LibraryPublicNumberTaskPermit>,
    dispatched: bool,
    acknowledged: bool,
    completed: Option<Completion>,
}
#[derive(Default)]
pub(in crate::application_runtime_host) struct PublicNumberTasks {
    pending: BTreeMap<HostTaskHandle, PendingNumber>,
}
fn public_failure(kind: LibraryCallErrorKind, code: &str, message: &str) -> LibraryCallError {
    LibraryCallError::new(kind, &format!("cell.public_number.{code}"), message)
}
fn protocol() -> LibraryCallError {
    public_failure(
        LibraryCallErrorKind::Protocol,
        "public_number_protocol",
        "public Number SDK Task handshake differs",
    )
}
fn reject(task: &mut NativeTask, error: &LibraryCallError) {
    let failure = match error.kind {
        LibraryCallErrorKind::Permission => PublicNumberWriteFailure::PermissionDenied,
        LibraryCallErrorKind::Budget => PublicNumberWriteFailure::BudgetExceeded,
        LibraryCallErrorKind::Cancelled => PublicNumberWriteFailure::Cancelled,
        LibraryCallErrorKind::Unavailable => PublicNumberWriteFailure::ContextUnavailable,
        LibraryCallErrorKind::Input => PublicNumberWriteFailure::InvalidInput,
        _ => PublicNumberWriteFailure::Protocol,
    };
    let _ = task.reject_public_number_write(failure);
}
impl PublicNumberTasks {
    #[cfg(test)]
    pub(in crate::application_runtime_host) fn request_queued(&self) -> bool {
        self.pending
            .values()
            .any(|p| p.dispatched && !p.acknowledged && p.completed.is_none())
    }

    pub(in crate::application_runtime_host) fn len(&self) -> usize {
        self.pending.len()
    }
    pub(super) fn has_call(&self, scope: &InvocationScope, call: &EffectCallId) -> bool {
        self.pending
            .values()
            .any(|p| p.scope == *scope && p.call == *call)
    }
    pub(super) fn remove(
        &mut self,
        scope: Option<&InvocationScope>,
        ticket: HostTaskHandle,
    ) -> bool {
        if self
            .pending
            .get(&ticket)
            .is_some_and(|p| scope.is_none_or(|scope| p.scope == *scope))
        {
            self.pending.remove(&ticket).unwrap().cancellation.cancel();
            true
        } else {
            false
        }
    }
    pub(super) fn retire_owner(&mut self, owner: OwnerHandle) -> usize {
        let keys: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(key, p)| (p.scope.owner == owner).then_some(*key))
            .collect();
        for key in &keys {
            self.remove(None, *key);
        }
        keys.len()
    }
    pub(super) fn close(&mut self) {
        for pending in self.pending.values() {
            pending.cancellation.cancel();
        }
        self.pending.clear();
    }
    pub(in crate::application_runtime_host) fn drain(
        &mut self,
        session: &mut RunSession,
        host: &dyn HostDispatcher,
        budget: &mut BuiltinAdvanceBudget,
    ) -> Result<(), String> {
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
            if pending.completed.is_none()
                && session.observe().state == RunState::Running
                && budget.work_allowance() > 0
            {
                if pending.task.is_none() {
                    match session.prepare_library_public_number_task(*ticket, host) {
                        Err(error) => pending.completed = Some(Err(error)),
                        Ok(permit) => {
                            pending.permit = Some(permit);
                            let grants = [ui_public_property::WRITE.to_owned()].into();
                            match ui_public_property::registered().start_task_exact(
                                pending.binding.reference(),
                                pending.arguments.take().unwrap(),
                                &grants,
                                TaskLimits::default(),
                                pending.cancellation.clone(),
                            ) {
                                Ok(task) => pending.task = Some(task),
                                Err(error) => pending.completed = Some(Err(sdk_error(error))),
                            }
                        }
                    }
                }
                if pending.completed.is_none() {
                    let permit = pending.permit.as_mut().unwrap();
                    let task = pending.task.as_mut().unwrap();
                    // Receipts drain even after revocation; this grants no new setter.
                    if pending.dispatched && !pending.acknowledged {
                        match session.take_library_public_number_write_ack(permit, host) {
                            Ok(Some(result)) => {
                                pending.acknowledged = true;
                                match result {
                                    Ok(()) => {
                                        if let Err(e) = task.complete_public_number_write(Ok(())) {
                                            pending.completed = Some(Err(sdk_error(e)));
                                        }
                                    }
                                    Err(error) => reject(task, &error),
                                }
                            }
                            Ok(None) => continue,
                            Err(error) => {
                                reject(task, &error);
                                pending.acknowledged = true;
                            }
                        }
                    }
                    if !pending.dispatched {
                        if let Err(error) =
                            session.revalidate_library_public_number_task(permit, host)
                        {
                            pending.completed = Some(Err(error));
                        }
                    }
                    if pending.completed.is_none() {
                        let allowance = budget.work_allowance();
                        // Permit/factory/ack work may consume the soft deadline.
                        // A zero-allowance SDK poll cannot issue a new request;
                        // defer it intact rather than invent a protocol failure.
                        if allowance == 0 {
                            continue;
                        }
                        let polled = task.poll(allowance);
                        let units = match &polled {
                            NativeTaskPoll::Pending { work_units }
                            | NativeTaskPoll::Ready { work_units, .. } => *work_units,
                            NativeTaskPoll::Consumed => 0,
                        };
                        if units > allowance || !budget.consume(units) {
                            pending.completed = Some(Err(public_failure(
                                LibraryCallErrorKind::Budget,
                                "public_number_slice",
                                "SDK public Number Task exceeded shared work allowance",
                            )));
                        } else {
                            match polled {
                                NativeTaskPoll::Ready { result, .. } => {
                                    pending.completed = Some(
                                        result
                                            .map_err(sdk_error)
                                            .and_then(|values| outputs(&pending.binding, values)),
                                    );
                                }
                                NativeTaskPoll::Consumed => {
                                    pending.completed = Some(Err(protocol()))
                                }
                                NativeTaskPoll::Pending { .. } => {
                                    if !pending.dispatched {
                                        if let Some(value) = task.take_public_number_write_request()
                                        {
                                            pending.dispatched = true;
                                            if let Err(error) = session
                                                .submit_library_public_number_write(
                                                    permit, value, host,
                                                )
                                            {
                                                reject(task, &error);
                                                pending.acknowledged = true;
                                            }
                                        } else {
                                            pending.completed = Some(Err(protocol()));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(result) = &mut pending.completed {
                let limits = session.limits();
                if completion_bytes(result) > limits.event_bytes
                    || completion_bytes(result) > limits.live_bytes
                {
                    *result = Err(public_failure(
                        LibraryCallErrorKind::Budget,
                        "completion",
                        "public Number completion exceeds this Run value budget",
                    ));
                }
                if completion_bytes(result) > limits.event_bytes
                    || completion_bytes(result) > limits.live_bytes
                {
                    return Err("Run cannot admit a bounded public Number failure".into());
                }
                match session.complete_library_task(*ticket, result.clone()) {
                    Ok(()) => removed.push(*ticket),
                    Err(error) if error.kind == RuntimeErrorKind::InvalidHandle => {
                        removed.push(*ticket)
                    }
                    Err(error) if error.kind == RuntimeErrorKind::Budget => {}
                    Err(error) => {
                        return Err(format!("public Number Task completion rejected: {error}"));
                    }
                }
            }
        }
        for ticket in removed {
            self.remove(None, ticket);
        }
        Ok(())
    }
}
impl FunctionTaskHost {
    pub(in crate::application_runtime_host) fn release_public_number_slots(
        &mut self,
        count: usize,
    ) {
        self.retained -= count * RESULT_RESERVATION;
    }
    pub(in crate::application_runtime_host) fn begin_public_number(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        scope.validate().map_err(|_| protocol())?;
        if call.invocation != scope.invocation
            || call.node.len() > 1024
            || !binding.is_task()
            || self.state != RunState::Running && self.debug_scope != Some(*scope)
        {
            return Err(protocol());
        }
        if self.len() >= TASK_LIMIT
            || self.retained > RETAINED_LIMIT - RESULT_RESERVATION
            || binding.retained_bytes() > 64 * 1024
        {
            return Err(public_failure(
                LibraryCallErrorKind::Budget,
                "public_number_slots",
                "public Number Task shared retention budget exceeded",
            ));
        }
        if self.public_number.has_call(scope, call)
            || self.builtin.has_call(scope, call)
            || self
                .pending
                .values()
                .any(|p| p.scope == *scope && p.call == *call)
        {
            return Err(protocol());
        }
        let mut inputs = BTreeMap::new();
        for (id, value) in binding.validate_inputs(arguments, 64 * 1024)? {
            let port = binding.inputs().get(&id).ok_or_else(protocol)?;
            inputs.insert(port.key.clone(), scalar_from_value(value)?);
        }
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.public_number.pending.insert(
            ticket,
            PendingNumber {
                scope: *scope,
                call: call.clone(),
                binding: binding.clone(),
                arguments: Some(CallArguments {
                    inputs,
                    parameters: Default::default(),
                }),
                cancellation: TaskCancellation::new(),
                task: None,
                permit: None,
                dispatched: false,
                acknowledged: false,
                completed: None,
            },
        );
        self.retained += RESULT_RESERVATION;
        self.notify_progress();
        Ok(ticket)
    }
}
