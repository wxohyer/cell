//! External algorithms use the existing VM HostTask continuation. This store
//! owns only bounded platform work/results and never advances the VM itself.
use crate::functions::{FunctionExecutionGrant, PreparedFunctionLibraries};
use blueprint::*;
use cell_blueprint_function::{
    CallArguments, ImplementationRef, OwnedOutputs, derive_parameter_id, wire,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_runtime::{CancelDisposition, RunSession, RunState, RuntimeErrorKind};
use std::{collections::BTreeMap, sync::Arc};

#[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
pub mod native;
#[cfg(all(
    not(target_arch = "wasm32"),
    not(all(unix, feature = "native-wasm-runtime"))
))]
#[path = "function_tasks/native_unsupported.rs"]
pub mod native;
#[cfg(not(target_arch = "wasm32"))]
use native as platform;

mod backend_policy;
use backend_policy::BackendPolicy;
pub mod buffer;
pub mod builtin;
pub mod host_progress;
mod object;
pub mod public_number;
pub mod typed;
#[cfg(target_arch = "wasm32")]
pub mod web;
#[cfg(target_arch = "wasm32")]
use web as platform;

// Logical owned allocations, not an engine/JS process RSS guarantee. One slot
// reserves 16 * 64 KiB: request/raw Wire, JS UTF-16/JSON, validated scalar maps,
// NativeOutput + App result + Runtime admission clone, and bounded metadata.
// The reservation exists BEFORE submit, including unpolled Promise results.
pub const RESULT_RESERVATION: usize = 1024 * 1024;
pub const RETAINED_LIMIT: usize = 8 * RESULT_RESERVATION;
pub const TASK_LIMIT: usize = RETAINED_LIMIT / RESULT_RESERVATION;

pub use cell_blueprint_function_wasm::supports_task_or_node_release_profile as supports_release_profile;

#[test]
fn player_registers_sync_functions_outside_the_task_adapter() {
    use cell_blueprint_function::LibraryTarget;
    for target in [LibraryTarget::Native, LibraryTarget::Web] {
        for profile in ["cell.sync-number.v1", "cell.sync-number-errors.v1"] {
            assert!(!supports_release_profile(target, profile));
            assert!(super::supports_function_release_profile(target, profile));
        }
        assert!(super::supports_function_release_profile(
            target,
            "cell.node.v2"
        ));
        assert!(!super::supports_function_release_profile(
            target,
            "cell.node.v3"
        ));
    }
}

pub(crate) type Completion = Result<HostValues, LibraryCallError>;
pub(crate) struct Pending {
    #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
    launch: Option<native::Launch>,
    wake: Option<crate::platform::RuntimeWaker>,
    scope: InvocationScope,
    call: EffectCallId,
    binding: CompiledLibraryCall,
    grant: FunctionExecutionGrant,
    task: Option<platform::Task>,
    buffer: Option<buffer::BufferPending>,
    typed: Option<typed::TypedPending>,
    object: Option<object::Work>,
    completed: Option<Completion>,
    progress: Option<host_progress::ProgressPending>,
    // Keeps NativeOutput's staging permit alive through admission/cancellation.
    output: Option<platform::Output>,
}
pub(crate) struct FunctionTaskHost {
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    pub(crate) native_helper: Option<crate::platform::NativeHelperProvider>,
    wake: Option<crate::platform::RuntimeWaker>,
    libraries: Arc<PreparedFunctionLibraries>,
    backend: Option<platform::Backend>,
    pending: BTreeMap<HostTaskHandle, Pending>,
    objects: object::Objects,
    builtin: builtin::BuiltinTasks,
    pub(crate) public_number: public_number::PublicNumberTasks,
    retained: usize,
    state: RunState,
    progress_finished: Vec<(InvocationScope, EffectCallId, Option<LibraryCallErrorKind>)>,
    debug_scope: Option<InvocationScope>,
}
impl FunctionTaskHost {
    fn backend_policy(&self) -> BackendPolicy {
        BackendPolicy {
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            native_helper: self.native_helper.clone(),
        }
    }
    pub fn pending_external_len(&self) -> usize {
        self.pending.len()
    }
    pub fn new(libraries: Arc<PreparedFunctionLibraries>) -> Self {
        Self {
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            native_helper: None,
            wake: None,
            libraries,
            backend: None,
            pending: BTreeMap::new(),
            objects: Default::default(),
            builtin: Default::default(),
            public_number: Default::default(),
            retained: 0,
            state: RunState::Preparing,
            progress_finished: Vec::new(),
            debug_scope: None,
        }
    }
    pub fn set_completion_waker(&mut self, wake: Option<crate::platform::RuntimeWaker>) {
        self.wake = wake.clone();
        for pending in self.pending.values_mut() {
            pending.wake = wake.clone();
            if let Some(task) = &mut pending.task {
                task.set_completion_waker(wake.clone());
            }
            if let Some(work) = &mut pending.buffer {
                work.set_completion_waker(wake.clone());
            }
            if let Some(work) = &mut pending.object {
                work.set_wake(wake.clone());
            }
            if let Some(work) = &mut pending.typed {
                work.set_completion_waker(wake.clone());
            }
        }
        if self.len() != 0 {
            self.notify_progress();
        }
    }
    pub fn notify_progress(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn scalar_receipt_ready_for_test(&self) -> bool {
        self.pending
            .values()
            .any(|pending| pending.task.as_ref().is_some_and(|task| task.is_finished()))
    }
    pub fn len(&self) -> usize {
        self.pending.len() + self.builtin.len() + self.public_number.len()
    }
    pub fn authorize(&self, binding: &CompiledLibraryCall) -> Result<(), LibraryCallError> {
        self.libraries.resolve(binding).map(|_| ())
    }
    pub fn synchronize_gate(&mut self, state: RunState) {
        let previous = self.state;
        self.state = state;
        if matches!(
            state,
            RunState::Stopped | RunState::Faulted | RunState::Completed
        ) {
            self.close();
        } else if previous != state
            && state == RunState::Running
            && (self.builtin.len() > 0
                || self.public_number.len() > 0
                || self
                    .pending
                    .values()
                    .any(|p| p.progress.is_some() || p.object.is_some()))
        {
            self.notify_progress();
        }
    }
    pub fn debug_enter(&mut self, scope: InvocationScope) {
        self.debug_scope = Some(scope);
    }
    pub fn debug_leave(&mut self, scope: InvocationScope) {
        if self.debug_scope == Some(scope) {
            self.debug_scope = None;
        }
    }
    pub fn begin(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        scope
            .validate()
            .map_err(|message| failure(LibraryCallErrorKind::Protocol, "scope", message))?;
        if call.invocation != scope.invocation {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "scope",
                "foreign effect invocation",
            ));
        }
        if self.state != RunState::Running && self.debug_scope != Some(*scope) {
            return Err(failure(
                LibraryCallErrorKind::Permission,
                "paused",
                "run does not permit this task",
            ));
        }
        if self.len() >= TASK_LIMIT || self.retained > RETAINED_LIMIT - RESULT_RESERVATION {
            return Err(failure(
                LibraryCallErrorKind::Budget,
                "staging",
                "external task retention slots are full",
            ));
        }
        if self.builtin.has_call(scope, call)
            || self.public_number.has_call(scope, call)
            || self
                .pending
                .values()
                .any(|pending| pending.scope == *scope && pending.call == *call)
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "duplicate",
                "effect already owns an external task",
            ));
        }
        // Cap copied contract text/containers as well as Wire payloads. Frozen
        // module bytes are separately capped at 8 MiB per task by the profile:
        // App-to-JS submission buffers total at most 64 MiB. Executor copies,
        // validation and compiled-module retention obey M2's own limits; this
        // result reservation is not their combined engine-memory accounting.
        let typed = matches!(&binding.reference().implementation,
            ImplementationRef::Wasm { profile, .. } if profile == cell_blueprint_function::TYPED_WASM_PROFILE);
        // Keep the pending binding plus its ticket/container overhead within
        // the existing slot reservation. Active typed Wire/engine peak has a
        // separate Runtime credit, admitted before any worker submission.
        let limit = if typed {
            RESULT_RESERVATION - 8 * 1024
        } else {
            64 * 1024
        };
        if binding.retained_bytes() > limit || binding.parameter_bytes() > limit {
            return Err(failure(
                LibraryCallErrorKind::Budget,
                "contract",
                "task contract exceeds copied metadata budget",
            ));
        }
        let implementation = self.libraries.resolve(binding)?;
        let module = implementation.module.clone();
        let grant = implementation.grant.clone();
        #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
        let launch = native::Launch::new(implementation)?;
        let ImplementationRef::Wasm {
            module_digest,
            entry_key,
            profile,
            abi_version,
            ..
        } = &binding.reference().implementation
        else {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "implementation",
                "WASM Task implementation required",
            ));
        };
        if *abi_version != module.section().abi_version
            || module.section().profile != *profile
            || !supports_release_profile(
                if cfg!(target_arch = "wasm32") {
                    cell_blueprint_function::LibraryTarget::Web
                } else {
                    cell_blueprint_function::LibraryTarget::Native
                },
                profile,
            )
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "profile",
                "frozen profile differs from dispatch",
            ));
        }
        if module.digest() != module_digest
            || module
                .entry(&binding.spec().id)
                .is_none_or(|entry| entry.entry_key != *entry_key)
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "identity_mismatch",
                "frozen module/entry differs",
            ));
        }
        if module.object_module().is_some()
            || profile == cell_blueprint_function::TYPED_WASM_PROFILE
        {
            let (object, typed) = if module.object_module().is_some() {
                (
                    Some(
                        self.objects
                            .queue(scope.instance, binding, module, arguments)?,
                    ),
                    None,
                )
            } else {
                (
                    None,
                    Some(typed::TypedPending::queued(
                        module,
                        *entry_key,
                        self.debug_scope == Some(*scope),
                    )),
                )
            };
            let ticket = HostTaskHandle {
                instance: scope.instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            };
            self.retained += RESULT_RESERVATION;
            self.pending.insert(
                ticket,
                Pending {
                    #[cfg(all(
                        unix,
                        not(target_arch = "wasm32"),
                        feature = "native-wasm-runtime"
                    ))]
                    launch: Some(launch),
                    wake: self.wake.clone(),
                    scope: *scope,
                    call: call.clone(),
                    binding: binding.clone(),
                    grant,
                    task: None,
                    buffer: None,
                    object,
                    typed,
                    completed: None,
                    progress: None,
                    output: None,
                },
            );
            self.notify_progress();
            return Ok(ticket);
        }
        if profile == cell_blueprint_function::buffer::PROFILE {
            let mut scalars = binding.validate_inputs(arguments, 64 * 1024)?;
            scalars.retain(|id, _| {
                binding.inputs()[id].value_type != cell_blueprint_function::ScalarType::Bytes
            });
            let scalar_bytes = scalars
                .values()
                .map(|value| {
                    visit_value(value, Default::default(), |_| Ok(()))
                        .map(|cost| cost.bytes)
                        .unwrap_or(usize::MAX)
                })
                .fold(0usize, usize::saturating_add);
            if scalar_bytes > 64 * 1024 {
                return Err(failure(
                    LibraryCallErrorKind::Budget,
                    "staging",
                    "buffer start scalar control exceeds intent reservation",
                ));
            }
            self.retained += RESULT_RESERVATION;
            let ticket = HostTaskHandle {
                instance: scope.instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            };
            self.pending.insert(
                ticket,
                Pending {
                    #[cfg(all(
                        unix,
                        not(target_arch = "wasm32"),
                        feature = "native-wasm-runtime"
                    ))]
                    launch: Some(launch),
                    wake: self.wake.clone(),
                    scope: *scope,
                    call: call.clone(),
                    binding: binding.clone(),
                    grant,
                    task: None,
                    typed: None,
                    object: None,
                    buffer: Some({
                        let mut work = buffer::BufferPending::queued(module, *entry_key, scalars);
                        work.accept_debug(self.debug_scope == Some(*scope));
                        work
                    }),
                    completed: None,
                    progress: None,
                    output: None,
                },
            );
            self.notify_progress();
            return Ok(ticket);
        }
        let request = request(binding, arguments)?;
        if self.backend.is_none() {
            self.backend = Some(self.backend_policy().create()?);
        }
        #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
        self.backend.as_mut().unwrap().set_launch(launch);
        self.retained += RESULT_RESERVATION;
        let mut task = match self.backend.as_mut().unwrap().submit(
            module,
            *entry_key,
            &binding.spec().id,
            request,
        ) {
            Ok(task) => task,
            Err(error) => {
                self.retained -= RESULT_RESERVATION;
                return Err(error);
            }
        };
        task.set_completion_waker(self.wake.clone());
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.pending.insert(
            ticket,
            Pending {
                #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
                launch: None,
                wake: self.wake.clone(),
                scope: *scope,
                call: call.clone(),
                binding: binding.clone(),
                grant,
                task: Some(task),
                buffer: None,
                typed: None,
                object: None,
                completed: None,
                progress: (profile == cell_blueprint_function::HOST_TASK_WASM_PROFILE)
                    .then(host_progress::ProgressPending::default),
                output: None,
            },
        );
        self.notify_progress();
        Ok(ticket)
    }
    /// Safe in Paused. Only queue admission occurs; this never ticks a VM/clock.
    pub fn drain(&mut self, session: &mut RunSession) -> Result<(), String> {
        let run = session.observe().run;
        let limits = session.limits();
        let mut removed = Vec::new();
        let mut fatal = None;
        let backend_policy = self.backend_policy();
        let heads = self.objects.heads(&self.pending, session);
        for (ticket, pending) in &mut self.pending {
            if pending.object.is_some() {
                if heads.contains(ticket)
                    && self.state == RunState::Running
                    && session.state() == RunState::Running
                {
                    match object::drain(
                        *ticket,
                        pending,
                        &mut self.objects,
                        &mut self.backend,
                        &backend_policy,
                        session,
                    ) {
                        Ok(true) => removed.push(*ticket),
                        Ok(false) => {}
                        Err(e) => {
                            fatal = Some(e);
                            break;
                        }
                    }
                }
                continue;
            }
            if pending.typed.is_some() {
                match typed::drain(
                    *ticket,
                    pending,
                    &mut self.backend,
                    session,
                    self.state,
                    &backend_policy,
                ) {
                    Ok(true) => removed.push(*ticket),
                    Ok(false) => {}
                    Err(error) => {
                        fatal = Some(error);
                        break;
                    }
                }
                continue;
            }
            if pending.buffer.is_some() {
                match buffer::drain(
                    *ticket,
                    pending,
                    &mut self.backend,
                    session,
                    self.state,
                    self.debug_scope,
                    &backend_policy,
                ) {
                    Ok(true) => removed.push(*ticket),
                    Ok(false) => {}
                    Err(error) => {
                        fatal = Some(error);
                        break;
                    }
                }
                continue;
            }
            if pending.scope.run != run
                || session
                    .validate_handle(RuntimeHandle::Instance(ticket.instance))
                    .is_err()
            {
                if let Some(task) = &pending.task {
                    task.cancel();
                }
                removed.push(*ticket);
                continue;
            }
            if !pending.grant.is_active() {
                if let Some(task) = &pending.task {
                    task.cancel();
                }
                pending.output = None;
                let first = pending
                    .completed
                    .as_ref()
                    .and_then(|r| r.as_ref().err())
                    .filter(|e| e.kind != LibraryCallErrorKind::Business)
                    .cloned();
                pending.completed = Some(Err(first.unwrap_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Permission,
                        "execution_grant",
                        "external package execution grant was revoked",
                    )
                })));
            }
            if pending.completed.is_none() {
                if let Some(output) = pending.task.as_mut().unwrap().poll() {
                    match output {
                        Ok(output) => {
                            pending.completed = Some(
                                output
                                    .values(&pending.binding)
                                    .and_then(|values| outputs(&pending.binding, values)),
                            );
                            pending.output = Some(output);
                        }
                        Err(error) => pending.completed = Some(Err(error)),
                    }
                } else {
                    continue;
                }
            }
            let result = pending.completed.as_mut().unwrap();
            // Runtime attributes errors with another bounded identity allocation.
            // Estimate exactly through its public Value visitor for scalar success.
            if completion_bytes(result) > limits.event_bytes
                || completion_bytes(result) > limits.live_bytes
            {
                pending.output = None;
                *result = Err(failure(
                    LibraryCallErrorKind::Budget,
                    "completion",
                    "external task result exceeds this Run's completion budget",
                ));
            }
            if completion_bytes(result) > limits.event_bytes
                || completion_bytes(result) > limits.live_bytes
            {
                fatal = Some(
                    "Run completion limits cannot admit a bounded external-task failure".to_owned(),
                );
                break;
            }
            match session.complete_library_task_with_outcome(*ticket, result.clone()) {
                Ok(outcome) => {
                    if pending.progress.is_some() {
                        self.progress_finished.push((
                            pending.scope,
                            pending.call.clone(),
                            outcome.error_kind,
                        ));
                    }
                    removed.push(*ticket);
                }
                Err(error) if error.kind == RuntimeErrorKind::Budget => {}
                Err(error) if error.kind == RuntimeErrorKind::InvalidHandle => {
                    removed.push(*ticket)
                }
                Err(error) => {
                    fatal = Some(format!("external task completion protocol failed: {error}"));
                    break;
                }
            }
        }
        for ticket in removed {
            self.remove(ticket);
        }
        if let Some(error) = fatal {
            self.close();
            return Err(error);
        }
        Ok(())
    }
    pub fn remove(&mut self, ticket: HostTaskHandle) {
        if let Some(removed) = self.pending.remove(&ticket) {
            self.retained -= RESULT_RESERVATION;
            if removed.object.is_some() && self.pending.values().any(|p| p.object.is_some()) {
                self.notify_progress();
            }
        }
    }
    pub fn cancel(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        disposition: CancelDisposition,
    ) {
        if disposition == CancelDisposition::CancelWork
            && self.public_number.remove(Some(scope), ticket)
        {
            self.retained -= RESULT_RESERVATION;
            return;
        }
        if disposition == CancelDisposition::CancelWork && self.builtin.cancel(scope, ticket) {
            self.retained -= RESULT_RESERVATION;
            return;
        }
        // Scalar tasks are invocation owned, never Application service work.
        if disposition == CancelDisposition::CancelWork
            && self.pending.get(&ticket).is_some_and(|p| p.scope == *scope)
        {
            if let Some(pending) = self.pending.get_mut(&ticket) {
                if let Some(typed) = &mut pending.typed {
                    typed.cancel();
                    return;
                }
                if let Some(buffer) = &mut pending.buffer {
                    buffer.cancel();
                    return;
                }
                if let Some(task) = &pending.task {
                    task.cancel();
                }
            }
            self.remove(ticket);
        }
    }
    pub fn retire_owner(&mut self, owner: OwnerHandle) {
        self.objects.retire(owner);
        self.retained -= self.builtin.retire_owner(owner) * RESULT_RESERVATION;
        self.retained -= self.public_number.retire_owner(owner) * RESULT_RESERVATION;
        let tickets = self
            .pending
            .iter()
            .filter_map(|(ticket, p)| (p.scope.owner == owner).then_some(*ticket))
            .collect::<Vec<_>>();
        for ticket in tickets {
            if let Some(pending) = self.pending.get_mut(&ticket) {
                if let Some(typed) = &mut pending.typed {
                    typed.cancel();
                    continue;
                }
                if let Some(buffer) = &mut pending.buffer {
                    buffer.cancel();
                    continue;
                }
                if let Some(task) = &pending.task {
                    task.cancel();
                }
            }
            self.remove(ticket);
        }
    }
    pub fn close(&mut self) {
        self.builtin.close();
        self.public_number.close();
        for pending in self.pending.values_mut() {
            if let Some(typed) = &mut pending.typed {
                typed.cancel();
            } else if let Some(buffer) = &mut pending.buffer {
                buffer.cancel();
            } else {
                if let Some(task) = &pending.task {
                    task.cancel();
                }
            }
        }
        self.pending.clear();
        self.objects = Default::default();
        self.progress_finished.clear();
        self.retained = 0;
        self.backend.take();
        self.debug_scope = None;
    }
}
impl Drop for FunctionTaskHost {
    fn drop(&mut self) {
        self.close();
    }
}
pub fn failure(
    kind: LibraryCallErrorKind,
    suffix: &str,
    message: impl Into<String>,
) -> LibraryCallError {
    LibraryCallError::new(kind, &format!("cell.wasm.{suffix}"), message)
}
pub fn request(
    binding: &CompiledLibraryCall,
    values: NamedValues,
) -> Result<Vec<u8>, LibraryCallError> {
    let mut inputs = BTreeMap::new();
    for (id, value) in binding.validate_inputs(values, 64 * 1024)? {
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
        .map_err(|error| {
            failure(
                LibraryCallErrorKind::Protocol,
                "parameter",
                error.to_string(),
            )
        })?;
        parameters.insert(parameter.key.clone(), binding.scalar_parameter(&id)?);
    }
    let encode = if matches!(&binding.reference().implementation,ImplementationRef::Wasm{profile,..} if profile==cell_blueprint_function::HOST_TASK_WASM_PROFILE)
    {
        cell_blueprint_function::host_task::encode_request
    } else {
        wire::encode_request
    };
    encode(
        binding.spec(),
        &CallArguments { inputs, parameters },
        wire::WireLimits::default(),
    )
    .map_err(crate::functions::builtin::sdk_error)
}
pub fn outputs(binding: &CompiledLibraryCall, output: OwnedOutputs) -> Completion {
    let output = output.into_values();
    let named = binding
        .outputs()
        .iter()
        .map(|(id, port)| {
            output
                .get(&port.key)
                .cloned()
                .map(|value| (*id, value_from_scalar(value)))
                .ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Output,
                        "output",
                        "complete output tuple is missing a declared port",
                    )
                })
        })
        .collect::<Result<NamedValues, _>>()?;
    let named = binding.validate_outputs(named, 64 * 1024)?;
    Ok(named
        .into_iter()
        .map(|(id, value)| (id.to_string(), value))
        .collect())
}
pub fn completion_bytes(result: &Completion) -> usize {
    match result {
        Ok(values) => values
            .iter()
            .try_fold(0usize, |total, (key, value)| {
                total.checked_add(key.len())?.checked_add(
                    visit_value(value, Default::default(), |_| Ok(()))
                        .ok()?
                        .bytes,
                )
            })
            .unwrap_or(usize::MAX),
        // Attributed errors may retain up to 4KiB text and exact ref/source.
        Err(error) => error
            .to_string()
            .len()
            .saturating_add(error.retained_bytes())
            .saturating_add(2048),
    }
}

#[cfg(test)]
mod buffer_tests;
#[cfg(test)]
mod capture_runtime_tests;
#[cfg(test)]
mod test_host;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
#[cfg(test)]
mod typed_tests;
