//! Buffer tasks share the original App map and Runtime ticket/FIFO. This module
//! owns only execution intents/transport and never issues a Runtime Bytes value.
use super::*;
use cell_blueprint_function::{ScalarConstraints, ScalarType, buffer as sdk};
use cell_runtime::{LibraryTaskBytesCompletion, LibraryTaskBytesPermit};
use std::sync::Mutex;
pub(crate) type SharedPermit = Arc<Mutex<Option<LibraryTaskBytesPermit>>>;
pub(crate) struct ExecutionLease {
    _permit: SharedPermit,
    _credit: BytesCopyReservation,
}
pub(crate) struct BufferPending {
    module: Arc<cell_blueprint_function_wasm::ValidatedModule>,
    entry: u32,
    scalars: Option<NamedValues>,
    debug_accepted: bool,
    shared: Option<SharedPermit>,
    task: Option<platform::BufferTask>,
    output: Option<platform::BufferOutput>,
    permit: Option<LibraryTaskBytesPermit>,
    failure: Option<LibraryCallError>,
    frozen: bool,
    cancelled: bool,
}
impl BufferPending {
    pub fn set_completion_waker(&mut self, wake: Option<crate::platform::RuntimeWaker>) {
        if let Some(task) = &mut self.task {
            task.set_completion_waker(wake);
        }
    }

    pub fn queued(
        module: Arc<cell_blueprint_function_wasm::ValidatedModule>,
        entry: u32,
        scalars: NamedValues,
    ) -> Self {
        Self {
            module,
            entry,
            scalars: Some(scalars),
            debug_accepted: false,
            shared: None,
            task: None,
            output: None,
            permit: None,
            failure: None,
            frozen: false,
            cancelled: false,
        }
    }
    #[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
    pub fn is_running(&self) -> bool {
        self.task.as_ref().is_some_and(|task| task.is_running())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }
    pub fn accept_debug(&mut self, accepted: bool) {
        self.debug_accepted = accepted;
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        if let Some(task) = &self.task {
            task.cancel();
        }
    }
    pub fn reject(&mut self, error: LibraryCallError) {
        // Used only before execution or after a terminal platform receipt.
        // Retiring execution retains its own Box until actual backend exit.
        self.output = None;
        self.permit = None;
        self.shared = None;
        self.scalars = None;
        self.failure = Some(error);
        self.frozen = false;
    }
}
impl Drop for BufferPending {
    fn drop(&mut self) {
        self.cancel();
    }
}
pub fn runtime_failure(error: cell_runtime::RuntimeError) -> LibraryCallError {
    let kind = match error.kind {
        RuntimeErrorKind::Budget => LibraryCallErrorKind::Budget,
        RuntimeErrorKind::InvalidHandle => LibraryCallErrorKind::Protocol,
        _ => LibraryCallErrorKind::Output,
    };
    failure(kind, "buffer_admission", error.to_string())
}
pub fn output_capacity(binding: &CompiledLibraryCall) -> Result<usize, LibraryCallError> {
    binding
        .outputs()
        .values()
        .filter(|port| port.value_type == ScalarType::Bytes)
        .try_fold(0usize, |sum, port| {
            let size = match port.constraints {
                ScalarConstraints::Bytes { max_bytes } => max_bytes as usize,
                _ => sdk::BufferLimits::default().block_bytes,
            };
            sum.checked_add(size)
                .filter(|sum| *sum <= sdk::BufferLimits::default().output_bytes)
                .ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Budget,
                        "buffer_capacity",
                        "frozen buffer output capacity exceeds aggregate ceiling",
                    )
                })
        })
}
pub fn start(
    ticket: HostTaskHandle,
    pending: &mut Pending,
    backend: &mut Option<platform::Backend>,
    session: &mut RunSession,
    policy: &BackendPolicy,
) -> Result<(), LibraryCallError> {
    let work = pending.buffer.as_mut().unwrap();
    let permit = session
        .prepare_library_task_bytes(ticket)
        .map_err(runtime_failure)?;
    if permit.scope() != pending.scope || permit.ticket() != ticket {
        return Err(failure(
            LibraryCallErrorKind::Protocol,
            "scope",
            "Runtime execution permit differs from original effect",
        ));
    }
    let input_bytes = permit
        .inputs()
        .values()
        .try_fold(0usize, |sum, pin| sum.checked_add(pin.len()))
        .ok_or_else(|| {
            failure(
                LibraryCallErrorKind::Budget,
                "buffer_capacity",
                "input copy size overflow",
            )
        })?;
    let capacity = output_capacity(&pending.binding)?;
    #[cfg(not(target_arch = "wasm32"))]
    let (copies, module_copies) = (2usize, 1usize);
    #[cfg(target_arch = "wasm32")]
    let (copies, module_copies) = (2usize, 4usize);
    let execution_bytes = 32usize * 1024 * 1024
        + input_bytes.saturating_mul(copies)
        + work.module.bytes().len().saturating_mul(module_copies)
        + 128 * 1024;
    let execution_credit = session
        .reserve_bytes_copy(pending.scope.owner, execution_bytes)
        .map_err(runtime_failure)?;
    let output_credit = session
        .reserve_bytes_copy(
            pending.scope.owner,
            capacity.saturating_add(RESULT_RESERVATION),
        )
        .map_err(runtime_failure)?;
    // All payload/guest/output reservations precede these copies and submit.
    let mut inputs = BTreeMap::new();
    let mut scalars = work.scalars.take().unwrap_or_default();
    for (id, port) in pending.binding.inputs() {
        let input = if port.value_type == ScalarType::Bytes {
            sdk::InputValue::Bytes(
                permit
                    .inputs()
                    .get(id)
                    .ok_or_else(|| {
                        failure(
                            LibraryCallErrorKind::Protocol,
                            "input",
                            "Runtime did not capture a declared Bytes input",
                        )
                    })?
                    .as_slice()
                    .to_vec(),
            )
        } else {
            sdk::InputValue::Scalar(scalar_from_value(scalars.remove(id).ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Input,
                    "input",
                    "missing frozen scalar input",
                )
            })?)?)
        };
        inputs.insert(port.key.clone(), input);
    }
    let mut parameters = BTreeMap::new();
    for parameter in &pending.binding.spec().parameters {
        let id = derive_parameter_id(
            pending.binding.reference().identity.library.namespace,
            &pending.binding.spec().id,
            &parameter.key,
        )
        .map_err(|error| {
            failure(
                LibraryCallErrorKind::Protocol,
                "parameter",
                error.to_string(),
            )
        })?;
        parameters.insert(
            parameter.key.clone(),
            pending.binding.scalar_parameter(&id)?,
        );
    }
    let limits = sdk::BufferLimits {
        output_bytes: capacity.max(1),
        ..Default::default()
    };
    let call = sdk::HostCall::prepare(
        pending.binding.spec(),
        sdk::CallArguments { inputs, parameters },
        limits,
    )
    .map_err(crate::functions::builtin::sdk_error)?;
    let shared = Arc::new(Mutex::new(Some(permit)));
    if backend.is_none() {
        *backend = Some(policy.create()?);
    }
    #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
    backend.as_mut().unwrap().set_launch(
        pending
            .launch
            .take()
            .ok_or_else(LibraryCallError::unavailable)?,
    );
    let mut task = backend.as_mut().unwrap().submit_buffer(
        work.module.clone(),
        work.entry,
        &pending.binding.spec().id,
        call,
        Box::new(ExecutionLease {
            _permit: shared.clone(),
            _credit: execution_credit,
        }),
        Box::new(output_credit),
        capacity,
    )?;
    work.shared = Some(shared);
    task.set_completion_waker(pending.wake.clone());
    work.task = Some(task);
    Ok(())
}
/// Returns true only after admission, or original scope retirement plus actual
/// transport retirement. No method here ticks a VM or resumes a paused clock.
pub fn drain(
    ticket: HostTaskHandle,
    pending: &mut Pending,
    backend: &mut Option<platform::Backend>,
    session: &mut RunSession,
    state: RunState,
    _debug_scope: Option<InvocationScope>,
    policy: &BackendPolicy,
) -> Result<bool, String> {
    let active = pending.scope.run == session.run_id()
        && session
            .validate_handle(RuntimeHandle::Instance(ticket.instance))
            .is_ok();
    let work = pending.buffer.as_mut().unwrap();
    if !active {
        work.cancel();
    }
    let revoked = !pending.grant.is_active();
    if revoked && work.task.is_some() && !work.frozen {
        work.task.as_ref().unwrap().cancel();
    }
    if work.task.is_none() && work.failure.is_none() {
        if work.cancelled {
            return Ok(true);
        }
        if revoked {
            work.reject(failure(
                LibraryCallErrorKind::Permission,
                "execution_grant",
                "external package execution grant was revoked",
            ));
        } else if state != RunState::Running && !work.debug_accepted {
            return Ok(false);
        } else if let Err(error) = start(ticket, pending, backend, session, policy) {
            pending.buffer.as_mut().unwrap().reject(error);
        }
    }
    let work = pending.buffer.as_mut().unwrap();
    if work.task.is_some()
        && work.output.is_none()
        && work.permit.is_none()
        && work.failure.is_none()
    {
        let Some(receipt) = work.task.as_mut().unwrap().poll() else {
            return Ok(false);
        };
        // poll is terminal only after actual guest/input retirement.
        if work.cancelled || !active {
            return Ok(true);
        }
        let shared = work
            .shared
            .take()
            .ok_or("missing original buffer execution permit")?;
        work.permit = shared
            .lock()
            .map_err(|_| "buffer permit mutex poisoned")?
            .take();
        if work.permit.is_none() {
            return Err("buffer execution permit was already consumed".into());
        }
        match receipt {
            Ok(output) => work.output = Some(output),
            Err(error) => work.reject(error),
        }
    }
    if work.cancelled || !active {
        return Ok(true);
    }
    if revoked {
        work.reject(failure(
            LibraryCallErrorKind::Permission,
            "execution_grant",
            "external package execution grant was revoked",
        ));
    }
    if !work.frozen && work.output.is_some() {
        let staged = work.output.as_mut().unwrap().stage(
            &pending.binding,
            session,
            work.permit.as_mut().unwrap(),
        );
        match staged.and_then(|scalars| {
            session
                .seal_library_task_outputs(work.permit.as_mut().unwrap(), scalars)
                .map_err(runtime_failure)
        }) {
            Ok(()) => {
                work.frozen = true;
                #[cfg(target_arch = "wasm32")]
                {
                    work.output = None;
                }
            }
            Err(error) => work.reject(error),
        }
    }
    if work.frozen {
        match session.complete_staged_library_task(work.permit.as_mut().unwrap()) {
            Ok(LibraryTaskBytesCompletion::Accepted) => return Ok(true),
            Ok(LibraryTaskBytesCompletion::RetryableNotAccepted) => return Ok(false),
            Err(error) => work.reject(runtime_failure(error)),
        }
    }
    if let Some(error) = &work.failure {
        let result = Err(error.clone());
        let limits = session.limits();
        if completion_bytes(&result) > limits.event_bytes
            || completion_bytes(&result) > limits.live_bytes
        {
            return Err("Run completion limits cannot admit a bounded buffer-task failure".into());
        }
        match session.complete_library_task(ticket, result) {
            Ok(()) => Ok(true),
            Err(error)
                if error.kind == RuntimeErrorKind::Budget
                    && error.message == "host completion queue full" =>
            {
                Ok(false)
            }
            Err(error) if error.kind == RuntimeErrorKind::InvalidHandle => Ok(true),
            Err(error) => Err(format!("buffer task failure admission failed: {error}")),
        }
    } else {
        Ok(false)
    }
}
