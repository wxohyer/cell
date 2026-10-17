//! Trusted Number library Task handshake. SDK factory/poll remains in the Host;
//! Runtime keeps receiver authority, once-only target work and typed acknowledgement.
use super::*;
use blueprint_definition::function_library::{CallableEffect, HostContextSpec};

const ACK_BYTES: usize = 8192;

/// One synchronous Number read, tied to the real RunSession borrow. The SDK
/// receives only the copied Number through its existing QueryContext adapter.
pub struct LibraryPublicNumberContext<'call> {
    session: &'call RunSession,
    scope: InvocationScope,
    call: &'call EffectCallId,
    binding: &'call CompiledLibraryCall,
    lease: &'call PublicEndpointLease,
    number: f64,
    epoch: u64,
}
impl LibraryPublicNumberContext<'_> {
    pub fn scope(&self) -> InvocationScope {
        self.scope
    }
    pub fn call(&self) -> &EffectCallId {
        self.call
    }
    pub fn binding(&self) -> &CompiledLibraryCall {
        self.binding
    }
    pub fn target(&self) -> InstanceHandle {
        self.lease.payload.target
    }
    pub fn endpoint_source(&self) -> FrozenResourceRef {
        self.lease.payload.source
    }
    pub fn definition_source(&self) -> DefinitionSourceKey {
        self.lease
            .payload
            .definition_source
            .expect("validated endpoint code source")
    }
    pub fn binding_owner(&self) -> BindingOwner {
        self.lease
            .payload
            .binding_owner
            .expect("validated endpoint binding site")
    }
    pub fn qualified(&self) -> blueprint_definition::QualifiedInterface {
        self.lease.payload.signature.qualified
    }
    pub fn number(&self) -> f64 {
        self.number
    }
    pub fn state_epoch(&self) -> u64 {
        self.epoch
    }
}
impl std::fmt::Debug for LibraryPublicNumberContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryPublicNumberContext")
            .field("run", &self.session.run_id())
            .field("scope", &self.scope)
            .field("target", &self.target())
            .finish_non_exhaustive()
    }
}

/// No public constructor, Clone, serde or caller-provided endpoint payload.
pub struct LibraryPublicNumberTaskPermit {
    ticket: HostTaskHandle,
    scope: InvocationScope,
    call: Arc<EffectCallId>,
    source: SourceLocation,
    _credit: Arc<BytesCopyReservation>,
}
impl std::fmt::Debug for LibraryPublicNumberTaskPermit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryPublicNumberTaskPermit")
            .field("ticket", &self.ticket)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}
impl LibraryPublicNumberTaskPermit {
    pub fn ticket(&self) -> HostTaskHandle {
        self.ticket
    }
    pub fn scope(&self) -> InvocationScope {
        self.scope
    }
}
pub(super) enum NumberTaskPhase {
    AwaitingRequest,
    Queued { ticket: HostTaskHandle },
    Acknowledged(Result<(), LibraryCallError>),
    AckTaken { success: bool },
    Aborted,
}
pub(crate) struct LibraryPublicNumberTask {
    pub(super) scope: InvocationScope,
    call: Arc<EffectCallId>,
    binding: Arc<CompiledLibraryCall>,
    lease: PublicEndpointLease,
    phase: NumberTaskPhase,
    permit_issued: bool,
    credit: Arc<BytesCopyReservation>,
}
fn protocol(message: &'static str) -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Protocol,
        "cell.library.public_number_task",
        message,
    )
}
fn runtime_error(error: RuntimeError) -> LibraryCallError {
    public_library_error(error)
}
fn boxed_error(error: LibraryCallError) -> RuntimeError {
    let mut result = RuntimeError::new(
        RuntimeErrorKind::Host,
        "public Number Task authorization failed",
    );
    result.library_error = Some(Box::new(error));
    result
}
impl RunSession {
    pub(crate) fn public_number_context<'call>(
        &'call self,
        scope: &InvocationScope,
        call: &'call EffectCallId,
        binding: &'call CompiledLibraryCall,
        lease: &'call PublicEndpointLease,
    ) -> Result<LibraryPublicNumberContext<'call>, LibraryCallError> {
        self.validate_public_library_scope(scope, call, binding)?;
        if binding.is_task()
            || binding.spec().effect != CallableEffect::Query
            || lease.payload.caller != scope.instance
            || binding.public_context_import() != Some(lease.payload.import)
        {
            return Err(protocol(
                "public Number reader requires the exact Query Function/import",
            ));
        }
        let number = self.public_ui_number(lease).map_err(runtime_error)?;
        let epoch = self
            .checked_host_epoch(scope.instance)
            .map_err(runtime_error)?;
        Ok(LibraryPublicNumberContext {
            session: self,
            scope: *scope,
            call,
            binding,
            lease,
            number,
            epoch,
        })
    }

    pub(crate) fn prepare_public_number_task_capture(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        target: RuntimeHandle,
    ) -> Result<LibraryPublicNumberTask, LibraryCallError> {
        self.validate_public_library_scope(scope, call, binding)?;
        if !binding.is_task() || binding.spec().effect != CallableEffect::Write {
            return Err(protocol("public Number writer requires a true Write Task"));
        }
        let import = binding
            .public_context_import()
            .ok_or_else(|| protocol("public interface import is absent"))?;
        let lease = self
            .resolve_public_endpoint(scope.instance, import, target)
            .map_err(runtime_error)?;
        self.public_ui_number_variable(
            &lease,
            binding.spec().capabilities == ["ui.public_property.write"],
        )
        .map_err(runtime_error)?;
        let frozen = self
            .instance(scope.instance)
            .map_err(runtime_error)?
            .program
            .required_library_calls
            .iter()
            .find(|candidate| candidate.as_ref() == binding)
            .cloned()
            .ok_or_else(|| protocol("public Number Task is not in the frozen program"))?;
        if self.public.library_number_tasks.len() >= self.limits.tasks {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Budget,
                "cell.library.public_number_capacity",
                "public Number Task capacity exceeded",
            ));
        }
        let bytes = std::mem::size_of::<LibraryPublicNumberTask>()
            .saturating_add(std::mem::size_of::<LibraryPublicNumberTaskPermit>())
            .saturating_add(std::mem::size_of::<EffectCallId>())
            .saturating_add(call.node.len())
            .saturating_add(ACK_BYTES + 256);
        let credit = Arc::new(
            self.reserve_bytes_copy(scope.owner, bytes)
                .map_err(runtime_error)?,
        );
        Ok(LibraryPublicNumberTask {
            scope: *scope,
            call: Arc::new(call.clone()),
            binding: frozen,
            lease,
            phase: NumberTaskPhase::AwaitingRequest,
            permit_issued: false,
            credit,
        })
    }
    pub(crate) fn capture_public_number_task(
        &mut self,
        ticket: HostTaskHandle,
        capture: LibraryPublicNumberTask,
    ) -> Result<(), LibraryCallError> {
        if ticket.instance != capture.scope.instance
            || self.scheduler.host_tickets.contains_key(&ticket)
            || self.public.library_number_tasks.contains_key(&ticket)
            || self.public.tickets.contains_key(&ticket)
        {
            return Err(protocol(
                "public Number Task returned a foreign or reused ticket",
            ));
        }
        self.public.library_number_tasks.insert(ticket, capture);
        Ok(())
    }
    pub(crate) fn validate_public_library_scope(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        let active = self
            .scheduler
            .tasks
            .get(&scope.task)
            .is_some_and(|task| task.scope == *scope)
            || self
                .inflight_allocation
                .is_some_and(|(actual, _)| actual == *scope);
        if !active
            || call.invocation != scope.invocation
            || scope.run != self.run
            || self.cleanup_owner.is_some()
            || !(self.state == RunState::Running
                || self.state == RunState::Paused && self.debug.stepping == Some(*scope))
        {
            return Err(protocol(
                "public Number context requires the actual active scope",
            ));
        }
        scope
            .validate()
            .map_err(|_| protocol("public Number scope is malformed"))?;
        let instance = self.instance(scope.instance).map_err(runtime_error)?;
        if self
            .owners
            .get(self.run, scope.owner)
            .map_err(runtime_error)?
            .state
            != OwnerState::Ready
            || binding.spec().host_context != Some(HostContextSpec::UiPublicPropertyNumber)
            || !instance
                .program
                .required_library_calls
                .iter()
                .any(|frozen| frozen.as_ref() == binding)
        {
            return Err(protocol(
                "public Number context differs from the Ready frozen instance",
            ));
        }
        Ok(())
    }
    fn public_number_task(
        &self,
        ticket: HostTaskHandle,
    ) -> Result<(&LibraryPublicNumberTask, SourceLocation), LibraryCallError> {
        if !matches!(self.state, RunState::Running | RunState::Paused) {
            return Err(protocol("public Number Task Run is not active"));
        }
        let record = self
            .public
            .library_number_tasks
            .get(&ticket)
            .ok_or_else(|| protocol("public Number Task capture is not current"))?;
        let task = self
            .scheduler
            .host_tickets
            .get(&ticket)
            .and_then(|task| self.scheduler.tasks.get(task))
            .ok_or_else(|| protocol("public Number Task has no suspended VM"))?;
        if task.scope != record.scope
            || ticket.instance != record.scope.instance
            || !matches!(task.vm.state(), InvocationState::Suspended(Suspension::HostTask { ticket: actual }) if *actual == ticket)
            || task.vm.suspended_library_call() != Some(record.binding.as_ref())
        {
            return Err(protocol(
                "public Number Task differs from actual suspended call",
            ));
        }
        if self
            .owners
            .get(self.run, record.scope.owner)
            .map_err(runtime_error)?
            .state
            != OwnerState::Ready
        {
            return Err(protocol("public Number Task caller is not Ready"));
        }
        self.instance(record.scope.instance)
            .map_err(runtime_error)?;
        let source = task
            .vm
            .source_location()
            .ok_or_else(|| protocol("public Number Task actual source is absent"))?;
        self.validate_runtime_message_source(&record.scope, &record.call, &source)?;
        Ok((record, source))
    }
    fn validate_public_number_permit(
        &self,
        permit: &LibraryPublicNumberTaskPermit,
        host: &dyn HostDispatcher,
    ) -> Result<&LibraryPublicNumberTask, LibraryCallError> {
        let (record, source) = self.public_number_task(permit.ticket)?;
        if record.scope != permit.scope || record.call != permit.call || source != permit.source {
            return Err(protocol(
                "public Number Task permit differs from original capture",
            ));
        }
        self.public_ui_number_variable(
            &record.lease,
            record.binding.spec().capabilities == ["ui.public_property.write"],
        )
        .map_err(runtime_error)?;
        if matches!(record.phase, NumberTaskPhase::Aborted) {
            return Err(protocol("public Number Task was aborted"));
        }
        host.authorize_library_call(&record.scope, &record.binding)?;
        Ok(record)
    }
    /// App calls after the real SDK factory has created the original Task and the
    /// VM has suspended. Repeated issue cannot grant another write opportunity.
    pub fn prepare_library_public_number_task(
        &mut self,
        ticket: HostTaskHandle,
        host: &dyn HostDispatcher,
    ) -> Result<LibraryPublicNumberTaskPermit, LibraryCallError> {
        if self.state != RunState::Running {
            return Err(protocol(
                "only Running may prepare a public Number Task permit",
            ));
        }
        let (record, source) = self.public_number_task(ticket)?;
        if record.permit_issued {
            return Err(protocol("public Number Task permit was already issued"));
        }
        self.public_ui_number_variable(
            &record.lease,
            record.binding.spec().capabilities == ["ui.public_property.write"],
        )
        .map_err(runtime_error)?;
        host.authorize_library_call(&record.scope, &record.binding)?;
        let permit = LibraryPublicNumberTaskPermit {
            ticket,
            scope: record.scope,
            call: record.call.clone(),
            source,
            _credit: record.credit.clone(),
        };
        self.public
            .library_number_tasks
            .get_mut(&ticket)
            .unwrap()
            .permit_issued = true;
        Ok(permit)
    }
    /// Revalidate immediately before a Host starts another real SDK poll.
    pub fn revalidate_library_public_number_task(
        &self,
        permit: &LibraryPublicNumberTaskPermit,
        host: &dyn HostDispatcher,
    ) -> Result<(), LibraryCallError> {
        if self.state != RunState::Running {
            return Err(protocol("only Running may poll a public Number Task"));
        }
        self.validate_public_number_permit(permit, host).map(|_| ())
    }
    /// Read the original public variable once after the real Task suspension.
    /// The permit never exposes its target/lease to the child or App callbacks.
    pub fn read_library_public_number_task(
        &mut self,
        permit: &LibraryPublicNumberTaskPermit,
        host: &dyn HostDispatcher,
    ) -> Result<f64, LibraryCallError> {
        if self.state != RunState::Running {
            return Err(protocol("only Running may read a public Number Task"));
        }
        let record = self.validate_public_number_permit(permit, host)?;
        if record.binding.spec().capabilities != ["ui.public_property.read"]
            || !matches!(record.phase, NumberTaskPhase::AwaitingRequest)
        {
            return Err(protocol(
                "public Number read capability or once-only phase differs",
            ));
        }
        let number = self
            .public_ui_number(&record.lease)
            .map_err(runtime_error)?;
        self.public
            .library_number_tasks
            .get_mut(&permit.ticket)
            .unwrap()
            .phase = NumberTaskPhase::AckTaken { success: true };
        Ok(number)
    }
    /// A Number request can be submitted once. The actual receiver is captured by
    /// Runtime; the SDK and application cannot replace it with another handle.
    pub fn submit_library_public_number_write(
        &mut self,
        permit: &LibraryPublicNumberTaskPermit,
        number: f64,
        host: &dyn HostDispatcher,
    ) -> Result<(), LibraryCallError> {
        if self.state != RunState::Running {
            return Err(protocol("only Running may submit a public Number request"));
        }
        let record = self.validate_public_number_permit(permit, host)?;
        if record.binding.spec().capabilities != ["ui.public_property.write"] {
            return Err(protocol(
                "public Number Task did not declare write capability",
            ));
        }
        if !matches!(record.phase, NumberTaskPhase::AwaitingRequest) {
            return Err(protocol("public Number Task request was already submitted"));
        }
        if !number.is_finite() {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Input,
                "cell.library.public_number_value",
                "public Number write is not finite",
            ));
        }
        let lease = record.lease.clone();
        let scope = record.scope;
        let call = record.call.as_ref().clone();
        let input = lease.payload.signature.inputs[0].id;
        let child = self
            .begin_public_request_at(
                scope,
                Some(call),
                lease,
                [(input, Value::Float(number))].into(),
            )
            .map_err(runtime_error)?;
        // begin_public_request_at creates exactly one target FIFO item. No effect
        // has run yet; attach its original library ticket before leaving borrow.
        let request = self
            .public
            .requests
            .values_mut()
            .find(|request| request.ticket == child)
            .expect("accepted Number request exists");
        request.library_origin = Some(permit.ticket);
        self.public
            .library_number_tasks
            .get_mut(&permit.ticket)
            .unwrap()
            .phase = NumberTaskPhase::Queued { ticket: child };
        Ok(())
    }
    /// Consume only the typed target-FIFO acknowledgement. SDK receives this ack,
    /// then its original Task must poll Ready before the VM completion is sent.
    pub fn take_library_public_number_write_ack(
        &mut self,
        permit: &mut LibraryPublicNumberTaskPermit,
        _host: &dyn HostDispatcher,
    ) -> Result<Option<Result<(), LibraryCallError>>, LibraryCallError> {
        // Draining an already produced typed receipt grants no new effect. A
        // revoked grant or retired target must still be able to deliver failure.
        let (record, source) = self.public_number_task(permit.ticket)?;
        if record.scope != permit.scope || record.call != permit.call || source != permit.source {
            return Err(protocol(
                "public Number Task acknowledgement permit differs",
            ));
        }
        let record = self
            .public
            .library_number_tasks
            .get_mut(&permit.ticket)
            .unwrap();
        if matches!(
            record.phase,
            NumberTaskPhase::AckTaken { .. } | NumberTaskPhase::Aborted
        ) {
            return Err(protocol(
                "public Number Task acknowledgement was already consumed",
            ));
        }
        let NumberTaskPhase::Acknowledged(result) = &record.phase else {
            return Ok(None);
        };
        let success = result.is_ok();
        let NumberTaskPhase::Acknowledged(result) =
            std::mem::replace(&mut record.phase, NumberTaskPhase::AckTaken { success })
        else {
            unreachable!()
        };
        Ok(Some(result))
    }
    pub(super) fn authorize_public_number_work(
        &self,
        original: HostTaskHandle,
        child: HostTaskHandle,
        host: &dyn HostDispatcher,
    ) -> RuntimeResult<()> {
        let (record, _) = self.public_number_task(original).map_err(boxed_error)?;
        if !matches!(record.phase, NumberTaskPhase::Queued { ticket } if ticket == child) {
            return Err(invalid(
                "public Number target FIFO item is no longer current",
            ));
        }
        self.public_ui_number_variable(&record.lease, true)?;
        host.authorize_library_call(&record.scope, &record.binding)
            .map_err(boxed_error)
    }
    pub(super) fn acknowledge_public_number_work(
        &mut self,
        original: HostTaskHandle,
        child: HostTaskHandle,
        result: RuntimeResult<()>,
    ) {
        self.public.tickets.remove(&child);
        self.public.replies.remove(&child);
        if let Some(record) = self.public.library_number_tasks.get_mut(&original)
            && matches!(record.phase, NumberTaskPhase::Queued { ticket } if ticket == child)
        {
            let result = result
                .map_err(|error| public_library_error(error).attributed(&record.binding, None));
            record.phase = NumberTaskPhase::Acknowledged(result);
        }
    }
    pub(crate) fn public_number_completion_allowed(
        &mut self,
        ticket: HostTaskHandle,
        success: bool,
    ) -> RuntimeResult<()> {
        let Some(record) = self.public.library_number_tasks.get(&ticket) else {
            return Ok(());
        };
        if success {
            if !matches!(record.phase, NumberTaskPhase::AckTaken { success: true }) {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Protocol,
                    "public Number Task completion precedes successful SDK acknowledgement",
                ));
            }
            return Ok(());
        }
        // A terminal SDK failure/cancellation before final completion must retire
        // any still queued setter, even if the original completion FIFO is full.
        let child = match record.phase {
            NumberTaskPhase::Queued { ticket } => Some(ticket),
            _ => None,
        };
        if let Some(child) = child {
            let task = self
                .public
                .requests
                .iter()
                .find_map(|(task, request)| (request.ticket == child).then_some(*task));
            if let Some(task) = task {
                self.public.requests.remove(&task);
                self.scheduler.active.retain(|_, current| *current != task);
                for queue in self.scheduler.ready.values_mut() {
                    queue.retain(|work| work.task != task);
                }
            }
            self.public.tickets.remove(&child);
            self.public.replies.remove(&child);
        }
        self.public
            .library_number_tasks
            .get_mut(&ticket)
            .unwrap()
            .phase = NumberTaskPhase::Aborted;
        Ok(())
    }
    pub(crate) fn cancel_library_public_number_task(
        &mut self,
        ticket: HostTaskHandle,
        host: &mut dyn HostDispatcher,
    ) {
        if let Some(record) = self.public.library_number_tasks.remove(&ticket)
            && let NumberTaskPhase::Queued { ticket: child } = record.phase
        {
            self.cancel_public_ticket(child, host);
        }
    }
}
