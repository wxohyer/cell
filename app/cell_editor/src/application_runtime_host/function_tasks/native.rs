//! App authority stays here; the child receives only the original bounded wire.
use super::*;
use cell_blueprint_function_wasm::{
    ValidatedModule,
    process::{Admission, ErrorKind, HelperPlan, ProcessError, Supervisor},
    real_profiles::{CheckedOutcome, ProcessBackend, ProcessCall, ValidatedProcessOutput},
};
mod helper;

/// Minted at original App admission, never renewed while a typed/buffer intent waits.
pub(super) struct Launch {
    admission: Admission,
    package: [u8; 32],
    source: [u8; 48],
    nonce: [u8; 16],
}
impl Launch {
    pub(super) fn new(
        implementation: &crate::frozen_function_input::PreparedFunctionImplementation,
    ) -> Result<Self, LibraryCallError> {
        let source = implementation.entry.package_source.ok_or_else(|| {
            failure(
                LibraryCallErrorKind::Protocol,
                "process_source",
                "frozen external package source missing",
            )
        })?;
        let ImplementationRef::Wasm { package_digest, .. } =
            &implementation.entry.reference.implementation
        else {
            return Err(LibraryCallError::unavailable());
        };
        let mut identity = [0; 48];
        identity[..16].copy_from_slice(&source.project.to_bytes());
        identity[16..32].copy_from_slice(&source.asset.to_bytes());
        identity[32..].copy_from_slice(&source.revision.to_bytes());
        Ok(Self {
            admission: Admission::begin(),
            package: helper::parse_digest(package_digest.strip_prefix("sha256:").unwrap_or(""))
                .ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Protocol,
                        "process_package",
                        "invalid frozen package digest",
                    )
                })?,
            source: identity,
            nonce: *uuid::Uuid::new_v4().as_bytes(),
        })
    }
}
pub(super) struct Backend {
    backend: Arc<ProcessBackend>,
    launch: Option<Launch>,
}
impl Backend {
    pub(super) fn new() -> Result<Self, LibraryCallError> {
        // One process supervisor for this App process, including stopped/old Runs.
        // ReapOverdue quarantine therefore cannot be reset by creating another Run.
        static BACKEND: std::sync::OnceLock<Result<Arc<ProcessBackend>, LibraryCallError>> =
            std::sync::OnceLock::new();
        let backend = BACKEND
            .get_or_init(|| {
                helper::plan().map(|plan| Arc::new(ProcessBackend::new(Supervisor::new(plan))))
            })
            .clone()?;
        Ok(Self {
            backend,
            launch: None,
        })
    }
    pub(super) fn set_launch(&mut self, launch: Launch) {
        self.launch = Some(launch);
    }
    fn call(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        request: Vec<u8>,
        inputs: BTreeMap<u32, Vec<u8>>,
        execution: Box<dyn Send>,
        output: Box<dyn Send>,
    ) -> Result<Call, LibraryCallError> {
        let launch = self.launch.take().ok_or_else(|| {
            failure(
                LibraryCallErrorKind::Protocol,
                "process_admission",
                "original process admission missing",
            )
        })?;
        let digest = module.digest().to_owned();
        let host_profile =
            module.section().profile == cell_blueprint_function::HOST_TASK_WASM_PROFILE;
        let number_profile =
            module.section().profile == cell_blueprint_function::PUBLIC_NUMBER_TASK_WASM_PROFILE;
        let animator_profile =
            module.section().profile == cell_blueprint_function::ANIMATOR_TASK_WASM_PROFILE;
        let task = if animator_profile {
            if !inputs.is_empty() {
                return Err(failure(
                    LibraryCallErrorKind::Protocol,
                    "animator_inputs",
                    "Animator scalar Task cannot carry buffers",
                ));
            }
            let mut token = [0; 32];
            token[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            token[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            let context = cell_blueprint_function_wasm::controlled_host::Context::new(token)
                .map_err(crate::builtin_function_libraries::sdk_error)?;
            self.backend.submit_animator(
                launch.admission,
                launch.nonce,
                module,
                entry,
                launch.package,
                launch.source,
                request,
                execution,
                output,
                context,
            )
        } else if number_profile {
            if !inputs.is_empty() {
                return Err(failure(
                    LibraryCallErrorKind::Protocol,
                    "number_inputs",
                    "public Number scalar Task cannot carry buffers",
                ));
            }
            let mut token = [0; 32];
            token[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            token[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            let context = cell_blueprint_function_wasm::controlled_host::Context::new(token)
                .map_err(crate::builtin_function_libraries::sdk_error)?;
            self.backend.submit_number(
                launch.admission,
                launch.nonce,
                module,
                entry,
                launch.package,
                launch.source,
                request,
                execution,
                output,
                context,
            )
        } else if host_profile {
            if !inputs.is_empty() {
                return Err(failure(
                    LibraryCallErrorKind::Protocol,
                    "host_inputs",
                    "Host scalar Task cannot carry buffers",
                ));
            }
            let mut token = [0; 32];
            token[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            token[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            let context = cell_blueprint_function_wasm::controlled_host::Context::new(token)
                .map_err(crate::builtin_function_libraries::sdk_error)?;
            self.backend.submit_host(
                launch.admission,
                launch.nonce,
                module,
                entry,
                launch.package,
                launch.source,
                request,
                execution,
                output,
                context,
            )
        } else {
            self.backend.submit(
                launch.admission,
                launch.nonce,
                module,
                entry,
                launch.package,
                launch.source,
                request,
                inputs,
                execution,
                output,
            )
        }
        .map_err(map_error)?;
        Ok(Call { task, digest })
    }
    pub(super) fn submit(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        _function: &str,
        request: Vec<u8>,
    ) -> Result<Task, LibraryCallError> {
        // C1's original eight execution slots retain request/module/IPC allocations
        // through reap. Scalar output metadata is bounded by the original 1 MiB slot.
        let reservation = Arc::new(ScalarReservation::reserve()?);
        self.call(
            module,
            entry,
            request,
            BTreeMap::new(),
            Box::new(reservation.clone()),
            Box::new(reservation),
        )
        .map(Task)
    }
    pub(super) fn submit_typed(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        _function: &str,
        request: Vec<u8>,
        lease: Box<dyn Send>,
    ) -> Result<TypedTask, LibraryCallError> {
        // Keep the original permit+credit across BOTH reap and output admission.
        let lease = Arc::new(std::sync::Mutex::new(lease));
        self.call(
            module,
            entry,
            request,
            BTreeMap::new(),
            Box::new(lease.clone()),
            Box::new(lease),
        )
        .map(TypedTask)
    }
    pub(super) fn submit_buffer(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        _function: &str,
        host: cell_blueprint_function::buffer::HostCall,
        execution: Box<dyn Send>,
        output: Box<dyn Send>,
        _capacity: usize,
    ) -> Result<BufferTask, LibraryCallError> {
        // Explicit bounded IPC copy; the original Runtime credit reserves its peak.
        let request = host.control().to_vec();
        let inputs = host.inputs().clone();
        drop(host);
        self.call(module, entry, request, inputs, execution, output)
            .map(BufferTask)
    }
}
// Original scalar result slot, now carried through actual reap and final admission.
// The global ledger also covers retired Runs; each slot additionally allows the
// immutable <=8 MiB module sender and two bounded 64 KiB IPC frames.
static SCALAR_SLOTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
pub(super) fn scalar_retention_slots_for_test() -> usize {
    SCALAR_SLOTS.load(std::sync::atomic::Ordering::Acquire)
}
struct ScalarReservation;
impl ScalarReservation {
    fn reserve() -> Result<Self, LibraryCallError> {
        use std::sync::atomic::Ordering;
        SCALAR_SLOTS
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < TASK_LIMIT).then_some(n + 1)
            })
            .map_err(|_| {
                failure(
                    LibraryCallErrorKind::Budget,
                    "staging",
                    "native scalar retention slots are full",
                )
            })?;
        Ok(Self)
    }
}
impl Drop for ScalarReservation {
    fn drop(&mut self) {
        SCALAR_SLOTS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}
struct Call {
    task: ProcessCall,
    digest: String,
}
impl Call {
    fn poll(&self) -> Option<Result<Receipt, LibraryCallError>> {
        self.task.try_recv().map(|r| {
            r.map_err(map_error).and_then(|output| {
                if let CheckedOutcome::Business(error) = output.outcome() {
                    return Err(crate::builtin_function_libraries::sdk_error(error.clone()));
                }
                Ok(Receipt {
                    output,
                    digest: self.digest.clone(),
                })
            })
        })
    }
}
struct Receipt {
    output: ValidatedProcessOutput,
    digest: String,
}
impl Receipt {
    fn check(&self, binding: &CompiledLibraryCall) -> Result<(), LibraryCallError> {
        if matches!(&binding.reference().implementation, ImplementationRef::Wasm { module_digest, .. } if module_digest == &self.digest)
        {
            Ok(())
        } else {
            Err(failure(
                LibraryCallErrorKind::Protocol,
                "identity_mismatch",
                "child result differs from original frozen module",
            ))
        }
    }
}
macro_rules! task {
    ($task:ident, $output:ident) => {
        pub(super) struct $task(Call);
        impl $task {
            pub(super) fn set_completion_waker(&mut self, wake: Option<eui_winit::HostWaker>) {
                self.0.task.set_completion_waker(wake);
            }
            pub(super) fn poll(&mut self) -> Option<Result<$output, LibraryCallError>> {
                self.0.poll().map(|r| r.map($output))
            }
            pub(super) fn cancel(&self) {
                self.0.task.cancel();
            }
            #[cfg(test)]
            pub(super) fn is_running(&self) -> bool {
                self.0.task.phase() != cell_blueprint_function_wasm::process::Phase::Deliverable
            }
            #[cfg(test)]
            pub(super) fn is_finished(&self) -> bool {
                self.0.task.phase() == cell_blueprint_function_wasm::process::Phase::Deliverable
            }
        }
        pub(super) struct $output(Receipt);
    };
}
task!(Task, Output);
task!(TypedTask, TypedOutput);
task!(BufferTask, BufferOutput);
impl Output {
    pub(super) fn values(
        &self,
        binding: &CompiledLibraryCall,
    ) -> Result<OwnedOutputs, LibraryCallError> {
        self.0.check(binding)?;
        if let CheckedOutcome::Scalar(values) = self.0.output.outcome() {
            Ok(values.clone())
        } else {
            Err(failure(
                LibraryCallErrorKind::Protocol,
                "profile",
                "expected scalar child candidate",
            ))
        }
    }
}
impl TypedOutput {
    pub(super) fn values<'a>(
        &'a self,
        binding: &CompiledLibraryCall,
    ) -> Result<&'a BTreeMap<String, cell_blueprint_function::typed::DataValue>, LibraryCallError>
    {
        self.0.check(binding)?;
        if let CheckedOutcome::Typed(values) = self.0.output.outcome() {
            Ok(values.values())
        } else {
            Err(failure(
                LibraryCallErrorKind::Protocol,
                "profile",
                "expected typed child candidate",
            ))
        }
    }
}
impl BufferOutput {
    pub(super) fn stage(
        &mut self,
        binding: &CompiledLibraryCall,
        session: &mut RunSession,
        permit: &mut cell_runtime::LibraryTaskBytesPermit,
    ) -> Result<NamedValues, LibraryCallError> {
        self.0.check(binding)?;
        let CheckedOutcome::Buffer(output) = self.0.output.outcome() else {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "profile",
                "expected buffer child candidate",
            ));
        };
        if output.buffers.len() + output.scalars.len() != binding.outputs().len()
            || output
                .buffers
                .keys()
                .chain(output.scalars.keys())
                .any(|key| !binding.outputs().values().any(|port| &port.key == key))
        {
            return Err(failure(
                LibraryCallErrorKind::Output,
                "output",
                "child output tuple differs from frozen ports",
            ));
        }
        let mut scalars = NamedValues::new();
        for (id, port) in binding.outputs() {
            if port.value_type == cell_blueprint_function::ScalarType::Bytes {
                let (slot, length) = output.buffers.get(&port.key).ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Output,
                        "output",
                        "missing Bytes member",
                    )
                })?;
                let bytes = self
                    .0
                    .output
                    .payloads()
                    .get(slot)
                    .filter(|bytes| bytes.len() == *length)
                    .ok_or_else(|| {
                        failure(
                            LibraryCallErrorKind::Protocol,
                            "output",
                            "child Bytes slot differs",
                        )
                    })?;
                session
                    .reserve_library_task_output(permit, *id, bytes.len())
                    .map_err(buffer::runtime_failure)?;
                permit
                    .write_output(*id, bytes)
                    .map_err(buffer::runtime_failure)?;
                permit.seal_output(*id).map_err(buffer::runtime_failure)?;
            } else {
                let value = output.scalars.get(&port.key).ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Output,
                        "output",
                        "missing scalar member",
                    )
                })?;
                scalars.insert(*id, value_from_scalar(value.clone()));
            }
        }
        Ok(scalars)
    }
}
fn map_error(error: ProcessError) -> LibraryCallError {
    if let Some(node) = error.node_error() {
        return crate::builtin_function_libraries::sdk_error(node.clone());
    }
    let (kind, code) = match error.kind {
        ErrorKind::Permission => (LibraryCallErrorKind::Permission, "host_permission"),
        ErrorKind::Unavailable => (LibraryCallErrorKind::Unavailable, "host_unavailable"),
        ErrorKind::InvalidInput => (LibraryCallErrorKind::Input, "host_input"),
        ErrorKind::Cancelled => (LibraryCallErrorKind::Cancelled, "cancelled"),
        ErrorKind::Timeout => (LibraryCallErrorKind::Timeout, "timeout"),
        ErrorKind::Trap | ErrorKind::Crash => (LibraryCallErrorKind::Trap, "process_failure"),
        ErrorKind::Budget => (LibraryCallErrorKind::Budget, "budget"),
        ErrorKind::Policy | ErrorKind::Start | ErrorKind::ReapOverdue => {
            (LibraryCallErrorKind::Unavailable, "helper_unavailable")
        }
        _ => (LibraryCallErrorKind::Protocol, "process_protocol"),
    };
    failure(kind, code, error.message)
}

pub(super) struct HostRequest(cell_blueprint_function_wasm::controlled_host::Request);
impl HostRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::host_task::GuestRequest, LibraryCallError> {
        self.0
            .guest()
            .map_err(crate::builtin_function_libraries::sdk_error)
    }
}
impl Task {
    pub(super) fn host_request(&mut self) -> Result<Option<HostRequest>, LibraryCallError> {
        Ok(self.0.task.try_host_request().map(HostRequest))
    }
    pub(super) fn reply_host(
        &mut self,
        request: HostRequest,
        accepted: bool,
    ) -> Result<(), LibraryCallError> {
        let response = request
            .0
            .response(accepted)
            .map_err(crate::builtin_function_libraries::sdk_error)?;
        self.0
            .task
            .reply_host(request.0, response)
            .map_err(map_error)
    }
}

pub(super) struct NumberRequest(cell_blueprint_function_wasm::controlled_number::Request);
impl NumberRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::public_number_host::GuestNumberRequest, LibraryCallError>
    {
        self.0
            .guest()
            .map_err(crate::builtin_function_libraries::sdk_error)
    }
}
impl Task {
    pub(super) fn number_request(&mut self) -> Result<Option<NumberRequest>, LibraryCallError> {
        Ok(self.0.task.try_number_request().map(NumberRequest))
    }
    pub(super) fn reply_number(
        &mut self,
        request: NumberRequest,
        status: u32,
        value: f64,
    ) -> Result<(), LibraryCallError> {
        let response = request
            .0
            .response(status, value)
            .map_err(crate::builtin_function_libraries::sdk_error)?;
        self.0
            .task
            .reply_number(request.0, response)
            .map_err(map_error)
    }
}

pub(super) struct AnimatorRequest(cell_blueprint_function_wasm::controlled_animator::Request);
impl AnimatorRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::animator_host::GuestAnimatorRequest, LibraryCallError>
    {
        self.0
            .guest()
            .map_err(crate::builtin_function_libraries::sdk_error)
    }
}
impl Task {
    pub(super) fn animator_request(&mut self) -> Result<Option<AnimatorRequest>, LibraryCallError> {
        Ok(self.0.task.try_animator_request().map(AnimatorRequest))
    }
    pub(super) fn reply_animator(
        &mut self,
        request: AnimatorRequest,
        status: u32,
        value: f64,
    ) -> Result<(), LibraryCallError> {
        let response = request
            .0
            .response(status, value)
            .map_err(crate::builtin_function_libraries::sdk_error)?;
        self.0
            .task
            .reply_animator(request.0, response)
            .map_err(map_error)
    }
}
