//! An owned permit is identity only. Every operation reconstructs the original
//! short borrowed object proof from the current registry/plan at a safe point.
use crate::*;
use blueprint::*;
use blueprint_definition::function_library::{
    ANIMATOR_TASK_WASM_PROFILE, HostContextObjectKind, HostContextSpec, ImplementationRef,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Clone, Copy, Debug)]
pub enum LibraryAnimatorTaskOperation {
    ReadSeconds,
    SeekSeconds(f64),
}
struct Identity {
    scope: InvocationScope,
    call: Arc<EffectCallId>,
    binding: usize,
    program: Arc<CompiledProgram>,
    plan: InstanceBindingPlan,
    binding_id: blueprint_definition::BindingId,
    object: RuntimeObjectHandle,
    source: OwnerLocalSource,
    issued: bool,
    attempted: bool,
    succeeded: bool,
    credit: Arc<BytesCopyReservation>,
}
#[derive(Default)]
pub(crate) struct AnimatorTasks {
    records: BTreeMap<HostTaskHandle, Identity>,
}
impl AnimatorTasks {
    pub(crate) fn remove_ticket(&mut self, t: HostTaskHandle) {
        self.records.remove(&t);
    }
    pub(crate) fn retire_task(&mut self, t: TaskId) {
        self.records.retain(|_, v| v.scope.task != t);
    }
    pub(crate) fn retire_owners(&mut self, ids: &BTreeSet<OwnerId>) {
        self.records
            .retain(|_, v| !ids.contains(&v.scope.owner.owner));
    }
}
pub(crate) struct AnimatorTaskCapture(Identity);
/// No constructor, Clone, serde, handles or writable identity fields.
pub struct LibraryAnimatorTaskPermit {
    ticket: HostTaskHandle,
    scope: InvocationScope,
    call: Arc<EffectCallId>,
    source: SourceLocation,
    _credit: Arc<BytesCopyReservation>,
}
impl LibraryAnimatorTaskPermit {
    pub fn ticket(&self) -> HostTaskHandle {
        self.ticket
    }
}
fn protocol(message: &'static str) -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Protocol,
        "cell.library.animator_task",
        message,
    )
}
fn allowed(binding: &CompiledLibraryCall) -> bool {
    matches!(&binding.reference().implementation,ImplementationRef::Wasm{profile,abi_version:1,..} if profile==ANIMATOR_TASK_WASM_PROFILE)
        && binding.spec().host_context
            == Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::Animator,
            })
        && binding.is_task()
}
fn same_plan(a: &InstanceBindingPlan, b: &InstanceBindingPlan) -> bool {
    a.binding_owner == b.binding_owner
        && a.endpoint_source == b.endpoint_source
        && a.definition_source == b.definition_source
        && a.bindings == b.bindings
        && a.initial_values == b.initial_values
        && a.variable_bindings == b.variable_bindings
        && a.imports == b.imports
}
impl RunSession {
    pub(crate) fn prepare_animator_task_capture(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
    ) -> Result<AnimatorTaskCapture, LibraryCallError> {
        if !allowed(binding)
            || call.node.len() > 1024
            || self.library_animator_tasks.records.len() >= self.limits.tasks
        {
            return Err(protocol("Animator Task metadata/capacity differs"));
        }
        // Validate short proof before allocating. Reserve copied plan+metadata before
        // Clone; only identities survive the callback, never a borrowed object view.
        let context = self.library_object_context(scope, call, binding)?;
        let binding_id = context.binding_id();
        let object = context.object();
        let source = context.source();
        let instance = self
            .instance(scope.instance)
            .map_err(|_| protocol("Animator instance retired"))?;
        let copy_bytes = instance
            .plan_bytes
            .checked_mul(2)
            .and_then(|n| n.checked_add(1024 + call.node.len()))
            .ok_or_else(|| crate::library_object_context::context_budget())?;
        let credit = Arc::new(
            self.reserve_bytes_copy(scope.owner, copy_bytes)
                .map_err(|_| crate::library_object_context::context_budget())?,
        );
        let instance = self
            .instance(scope.instance)
            .map_err(|_| protocol("Animator instance retired"))?;
        let plan = instance
            .binding_plan
            .as_ref()
            .ok_or_else(|| protocol("Animator plan absent"))?
            .clone();
        Ok(AnimatorTaskCapture(Identity {
            scope: *scope,
            call: Arc::new(call.clone()),
            binding: binding as *const _ as usize,
            program: instance.program.clone(),
            plan,
            binding_id,
            object,
            source,
            issued: false,
            attempted: false,
            succeeded: false,
            credit,
        }))
    }
    pub(crate) fn capture_animator_task(
        &mut self,
        ticket: HostTaskHandle,
        capture: AnimatorTaskCapture,
    ) -> Result<(), LibraryCallError> {
        if ticket.instance != capture.0.scope.instance
            || self.scheduler.host_tickets.contains_key(&ticket)
            || self.library_animator_tasks.records.contains_key(&ticket)
        {
            return Err(protocol("Animator Task reused/foreign ticket"));
        }
        self.library_animator_tasks
            .records
            .insert(ticket, capture.0);
        Ok(())
    }
    fn animator_task_identity(
        &self,
        ticket: HostTaskHandle,
    ) -> Result<(&Identity, &CompiledLibraryCall, SourceLocation), LibraryCallError> {
        if !matches!(self.state, RunState::Running | RunState::Paused)
            || self.cleanup_owner.is_some()
        {
            return Err(protocol("Animator Task Run is inactive"));
        }
        let r = self
            .library_animator_tasks
            .records
            .get(&ticket)
            .ok_or_else(|| protocol("Animator Task capture absent"))?;
        let task = self
            .scheduler
            .host_tickets
            .get(&ticket)
            .and_then(|t| self.scheduler.tasks.get(t))
            .ok_or_else(|| protocol("Animator Task has no actual suspended VM"))?;
        let binding = task
            .vm
            .suspended_library_call()
            .ok_or_else(|| protocol("Animator Task is not a LibraryCall"))?;
        if task.scope != r.scope
            || binding as *const _ as usize != r.binding
            || !matches!(task.vm.state(),InvocationState::Suspended(Suspension::HostTask{ticket:t}) if *t==ticket)
        {
            return Err(protocol("Animator Task suspension differs"));
        }
        let instance = self
            .instance(r.scope.instance)
            .map_err(|_| protocol("Animator instance retired"))?;
        if !Arc::ptr_eq(&instance.program, &r.program)
            || !instance
                .binding_plan
                .as_ref()
                .is_some_and(|p| same_plan(p, &r.plan))
        {
            return Err(protocol(
                "Animator frozen program or complete binding plan changed",
            ));
        }
        let context = self.library_object_context(&r.scope, &r.call, binding)?;
        if context.object() != r.object
            || context.source() != r.source
            || context.binding_id() != r.binding_id
        {
            return Err(protocol("Animator original object/source changed"));
        }
        let source = task
            .vm
            .source_location()
            .ok_or_else(|| protocol("Animator actual source absent"))?;
        self.validate_runtime_message_source(&r.scope, &r.call, &source)?;
        Ok((r, binding, source))
    }
    pub fn prepare_library_animator_task(
        &mut self,
        ticket: HostTaskHandle,
        host: &dyn HostDispatcher,
    ) -> Result<LibraryAnimatorTaskPermit, LibraryCallError> {
        if self.state != RunState::Running {
            return Err(protocol("only Running may issue Animator permit"));
        }
        let (r, binding, source) = self.animator_task_identity(ticket)?;
        if r.issued {
            return Err(protocol("Animator permit already issued"));
        }
        host.authorize_library_call(&r.scope, binding)?;
        let permit = LibraryAnimatorTaskPermit {
            ticket,
            scope: r.scope,
            call: r.call.clone(),
            source,
            _credit: r.credit.clone(),
        };
        self.library_animator_tasks
            .records
            .get_mut(&ticket)
            .unwrap()
            .issued = true;
        Ok(permit)
    }
    pub fn revalidate_library_animator_task(
        &self,
        permit: &LibraryAnimatorTaskPermit,
        host: &dyn HostDispatcher,
    ) -> Result<(), LibraryCallError> {
        if self.state != RunState::Running {
            return Err(protocol("only Running may operate Animator Task"));
        }
        let (r, binding, source) = self.animator_task_identity(permit.ticket)?;
        if r.scope != permit.scope || r.call != permit.call || source != permit.source || !r.issued
        {
            return Err(protocol(
                "Animator permit differs from original call/source",
            ));
        }
        host.authorize_library_call(&r.scope, binding)
    }
    pub fn library_animator_task_ready(
        &self,
        permit: &LibraryAnimatorTaskPermit,
        host: &dyn HostDispatcher,
    ) -> Result<bool, LibraryCallError> {
        self.revalidate_library_animator_task(permit, host)?;
        Ok(self
            .scheduler
            .active
            .get(&permit.scope.owner.owner)
            .is_none_or(|task| *task == permit.scope.task))
    }
    pub fn perform_library_animator_task(
        &mut self,
        permit: &LibraryAnimatorTaskPermit,
        operation: LibraryAnimatorTaskOperation,
        host: &mut dyn HostDispatcher,
    ) -> Result<f64, LibraryCallError> {
        self.revalidate_library_animator_task(permit, host)?;
        if !self.library_animator_task_ready(permit, host)? {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Unavailable,
                "cell.library.animator_task_busy",
                "another invocation owns the Owner synchronous segment",
            ));
        }
        let (r, binding, _) = self.animator_task_identity(permit.ticket)?;
        if r.attempted {
            return Err(protocol("Animator request was already attempted"));
        }
        let seek = match operation {
            LibraryAnimatorTaskOperation::ReadSeconds => {
                if binding.spec().capabilities != ["animator.get_phase"] {
                    return Err(protocol("Animator read capability differs"));
                }
                None
            }
            LibraryAnimatorTaskOperation::SeekSeconds(seconds) => {
                if binding.spec().capabilities != ["animator.seek"] || !seconds.is_finite() {
                    return Err(protocol("Animator seek capability/value differs"));
                }
                Some(seconds)
            }
        };
        let epochs = if seek.is_some() {
            Some(
                self.next_shared_host_epochs(r.scope.instance)
                    .map_err(|_| crate::library_object_context::context_budget())?,
            )
        } else {
            None
        };
        self.library_animator_tasks
            .records
            .get_mut(&permit.ticket)
            .unwrap()
            .attempted = true;
        let result = {
            let (r, binding, _) = self.animator_task_identity(permit.ticket)?;
            let context = self.library_object_context(&r.scope, &r.call, binding)?;
            host.library_animator_task_operation(&r.scope, &r.call, binding, operation, &context)
        };
        if let Some((state, query)) = epochs {
            self.instances
                .get_mut(&permit.scope.instance.instance)
                .expect("Host callback has no RunSession access")
                .state_epoch = state;
            self.query_epoch = query;
        }
        let result = result.and_then(|v| {
            if v.is_finite() {
                Ok(if v == 0.0 { 0.0 } else { v })
            } else {
                Err(protocol("Animator callback returned nonfinite Number"))
            }
        });
        self.library_animator_tasks
            .records
            .get_mut(&permit.ticket)
            .unwrap()
            .succeeded = result.is_ok();
        result
    }
    pub(crate) fn animator_task_completion_allowed(
        &self,
        ticket: HostTaskHandle,
        success: bool,
    ) -> RuntimeResult<()> {
        if success
            && self
                .library_animator_tasks
                .records
                .get(&ticket)
                .is_some_and(|r| !r.attempted || !r.succeeded)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "Animator completion precedes original operation acknowledgement",
            ));
        }
        Ok(())
    }
}
