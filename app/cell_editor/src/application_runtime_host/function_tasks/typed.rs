//! Typed algorithms retain one original Runtime permit and the original FIFO.
use super::*;
use cell_blueprint_function::typed::DataValue as AuthorValue;
use cell_runtime::{LibraryTaskTypedCompletion, LibraryTaskTypedPermit};
use std::sync::Mutex;
type SharedPermit = Arc<Mutex<Option<LibraryTaskTypedPermit>>>;
struct CallLease {
    _permit: SharedPermit,
    _credit: BytesCopyReservation,
}
pub(super) struct TypedPending {
    module: Arc<cell_blueprint_function_wasm::ValidatedModule>,
    entry: u32,
    debug_accepted: bool,
    shared: Option<SharedPermit>,
    task: Option<platform::TypedTask>,
    output: Option<platform::TypedOutput>,
    permit: Option<LibraryTaskTypedPermit>,
    failure: Option<LibraryCallError>,
    cancelled: bool,
}
impl TypedPending {
    #[cfg(test)]
    pub(super) fn is_staged(&self) -> bool {
        self.permit.as_ref().is_some_and(|p| p.is_staged())
    }
    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        self.task.as_ref().is_some_and(|t| t.is_running())
    }
    pub(super) fn queued(
        module: Arc<cell_blueprint_function_wasm::ValidatedModule>,
        entry: u32,
        debug_accepted: bool,
    ) -> Self {
        Self {
            module,
            entry,
            debug_accepted,
            shared: None,
            task: None,
            output: None,
            permit: None,
            failure: None,
            cancelled: false,
        }
    }
    pub(super) fn cancel(&mut self) {
        self.cancelled = true;
        if let Some(task) = &self.task {
            task.cancel();
        }
    }
}
impl Drop for TypedPending {
    fn drop(&mut self) {
        self.cancel();
    }
}
fn runtime_error(e: cell_runtime::RuntimeError) -> LibraryCallError {
    failure(
        if e.kind == RuntimeErrorKind::Budget {
            LibraryCallErrorKind::Budget
        } else {
            LibraryCallErrorKind::Protocol
        },
        "typed_admission",
        e.to_string(),
    )
}
fn start(
    ticket: HostTaskHandle,
    pending: &mut Pending,
    backend: &mut Option<platform::Backend>,
    session: &mut RunSession,
) -> Result<(), LibraryCallError> {
    let work = pending.typed.as_mut().unwrap();
    let mut permit = session
        .prepare_library_task_typed(ticket)
        .map_err(runtime_error)?;
    if permit.scope() != pending.scope || permit.binding() != &pending.binding {
        return Err(failure(
            LibraryCallErrorKind::Protocol,
            "scope",
            "typed Runtime permit differs from original dispatch",
        ));
    }
    // Native Store is destroyed before typed DTO decode; Worker is terminated
    // before strict response acceptance. One peak pool covers those disjoint phases.
    #[cfg(not(target_arch = "wasm32"))]
    let overhead = 0usize;
    #[cfg(target_arch = "wasm32")]
    let overhead = 8 * 1024 * 1024 + work.module.bytes().len() * 4;
    let credit = session
        .reserve_bytes_copy(
            pending.scope.owner,
            cell_blueprint_function::typed::wire::HOST_STAGING_BYTES + overhead,
        )
        .map_err(runtime_error)?;
    let inputs = session
        .take_library_task_typed_inputs(&mut permit)
        .map_err(runtime_error)?;
    let mut parameters = BTreeMap::new();
    for p in &pending.binding.spec().parameters {
        let id = derive_parameter_id(
            pending.binding.reference().identity.library.namespace,
            &pending.binding.spec().id,
            &p.key,
        )
        .map_err(|e| failure(LibraryCallErrorKind::Protocol, "parameter", e.to_string()))?;
        let v = &pending.binding.parameters()[&id];
        let v = match v {
            cell_blueprint_function::ScalarValue::Boolean(v) => AuthorValue::Boolean(*v),
            cell_blueprint_function::ScalarValue::Integer(v) => AuthorValue::Integer(*v),
            cell_blueprint_function::ScalarValue::Number(v) => AuthorValue::Number(*v),
            cell_blueprint_function::ScalarValue::String(v) => AuthorValue::String(v.clone()),
        };
        parameters.insert(p.key.clone(), v);
    }
    let request = cell_blueprint_function::typed::wire::encode_request(
        &work.module.section().library,
        pending.binding.spec(),
        cell_blueprint_function::typed::CallArguments { inputs, parameters },
        Default::default(),
    )
    .map_err(crate::builtin_function_libraries::sdk_error)?;
    let shared = Arc::new(Mutex::new(Some(permit)));
    if backend.is_none() {
        *backend = Some(platform::Backend::new()?);
    }
    let task = backend.as_mut().unwrap().submit_typed(
        work.module.clone(),
        work.entry,
        &pending.binding.spec().id,
        request,
        Box::new(CallLease {
            _permit: shared.clone(),
            _credit: credit,
        }),
    )?;
    work.shared = Some(shared);
    work.task = Some(task);
    Ok(())
}
pub(super) fn drain(
    ticket: HostTaskHandle,
    pending: &mut Pending,
    backend: &mut Option<platform::Backend>,
    session: &mut RunSession,
    state: RunState,
) -> Result<bool, String> {
    let active = pending.scope.run == session.run_id()
        && session
            .validate_handle(RuntimeHandle::Instance(ticket.instance))
            .is_ok();
    let revoked = !pending.grant.is_active();
    let work = pending.typed.as_mut().unwrap();
    if !active {
        work.cancel();
    }
    if revoked {
        if let Some(task) = &work.task {
            task.cancel();
        }
    }
    if work.task.is_none() && work.failure.is_none() {
        if work.cancelled {
            return Ok(true);
        }
        if revoked {
            work.failure = Some(failure(
                LibraryCallErrorKind::Permission,
                "execution_grant",
                "typed execution grant was revoked",
            ));
        } else if state != RunState::Running && !work.debug_accepted {
            return Ok(false);
        } else if let Err(error) = start(ticket, pending, backend, session) {
            pending.typed.as_mut().unwrap().failure = Some(error);
        }
    }
    let work = pending.typed.as_mut().unwrap();
    if work.task.is_some()
        && work.output.is_none()
        && work.permit.is_none()
        && work.failure.is_none()
    {
        let Some(receipt) = work.task.as_mut().unwrap().poll() else {
            return Ok(false);
        };
        if work.cancelled || !active {
            return Ok(true);
        }
        let shared = work
            .shared
            .take()
            .ok_or("missing original typed execution permit")?;
        work.permit = shared
            .lock()
            .map_err(|_| "typed permit mutex poisoned")?
            .take();
        if work.permit.is_none() {
            return Err("typed permit already consumed".into());
        }
        match receipt {
            Ok(output) => work.output = Some(output),
            Err(error) => work.failure = Some(error),
        }
    }
    if work.cancelled || !active {
        return Ok(true);
    }
    if revoked {
        work.output = None;
        work.permit = None;
        work.shared = None;
        work.failure = Some(failure(
            LibraryCallErrorKind::Permission,
            "execution_grant",
            "typed execution grant was revoked",
        ));
    }
    if let Some(permit) = work.permit.as_mut() {
        if !permit.is_staged() {
            if let Some(error) = work.failure.take() {
                session
                    .stage_library_task_typed_error(permit, error)
                    .map_err(|e| e.to_string())?;
            } else if let Some(output) = &work.output {
                match output.values(&pending.binding).and_then(|v| {
                    session
                        .stage_library_task_typed_outputs(permit, v)
                        .map_err(runtime_error)
                }) {
                    Ok(()) => {}
                    Err(error) => {
                        session
                            .stage_library_task_typed_error(permit, error)
                            .map_err(|e| e.to_string())?;
                        work.output = None;
                    }
                }
            } else {
                return Ok(false);
            }
        }
        return match session.complete_staged_library_task_typed(permit) {
            Ok(LibraryTaskTypedCompletion::Accepted) => Ok(true),
            Ok(LibraryTaskTypedCompletion::RetryableNotAccepted) => Ok(false),
            Err(e) if e.kind == RuntimeErrorKind::InvalidHandle => {
                // InvalidHandle also reports expired source proof. An actual
                // live ticket still needs a bounded failure receipt.
                work.output = None;
                work.permit = None;
                work.shared = None;
                let error = failure(
                    LibraryCallErrorKind::Unavailable,
                    "typed_source",
                    e.to_string(),
                );
                match session.complete_library_task(ticket, Err(error.clone())) {
                    Ok(()) => Ok(true),
                    Err(error) if error.kind == RuntimeErrorKind::InvalidHandle => Ok(true),
                    Err(queue_error) if queue_error.kind == RuntimeErrorKind::Budget => {
                        work.failure = Some(error);
                        Ok(false)
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
            Err(e) => Err(e.to_string()),
        };
    }
    if let Some(error) = &work.failure {
        return match session.complete_library_task(ticket, Err(error.clone())) {
            Ok(()) => Ok(true),
            Err(e) if e.kind == RuntimeErrorKind::Budget => Ok(false),
            Err(e) if e.kind == RuntimeErrorKind::InvalidHandle => Ok(true),
            Err(e) => Err(e.to_string()),
        };
    }
    Ok(false)
}
