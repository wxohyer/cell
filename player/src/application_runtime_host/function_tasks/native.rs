//! App authority stays here; the child receives only the original bounded wire.
use super::*;
pub use crate::platform::helper::parse_digest;
use cell_blueprint_function_wasm::{
    ValidatedModule,
    process::{Admission, ErrorKind, HelperPlan, ProcessError, Supervisor},
    real_profiles::{CheckedOutcome, ProcessBackend, ProcessCall, ValidatedProcessOutput},
};

/// Minted at original App admission, never renewed while a typed/buffer intent waits.
pub(crate) struct Launch {
    admission: Admission,
    package: [u8; 32],
    source: [u8; 48],
    nonce: [u8; 16],
}
impl Launch {
    pub fn new(
        implementation: &crate::functions::PreparedFunctionImplementation,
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
            package: parse_digest(package_digest.strip_prefix("sha256:").unwrap_or(""))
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
pub(crate) struct Backend {
    backend: Arc<ProcessBackend>,
    launch: Option<Launch>,
}
struct SharedBackend {
    plan: HelperPlan,
    backend: Arc<ProcessBackend>,
}
// One process supervisor including stopped/old Runs; observation must not initialize it.
static BACKEND: std::sync::OnceLock<SharedBackend> = std::sync::OnceLock::new();
fn drain_state_for(
    cache: &std::sync::OnceLock<SharedBackend>,
) -> Option<cell_blueprint_function_wasm::process::SupervisorDrainState> {
    cache.get().map(|shared| shared.backend.drain_state())
}
pub(in crate::application_runtime_host) fn drain_state()
-> Option<cell_blueprint_function_wasm::process::SupervisorDrainState> {
    drain_state_for(&BACKEND)
}
fn backend_for(
    cache: &std::sync::OnceLock<SharedBackend>,
    provider: Option<&crate::platform::NativeHelperProvider>,
) -> Result<Arc<ProcessBackend>, LibraryCallError> {
    // A missing/unusable local manifest has executed no guest. Reject it before
    // touching the process-wide supervisor; it cannot poison a later valid Run.
    let provider = provider.ok_or_else(|| {
        failure(
            LibraryCallErrorKind::Unavailable,
            "helper_manifest",
            "Native helper policy was not supplied by this executable",
        )
    })?;
    let plan = provider()?;
    let shared = cache.get_or_init(|| SharedBackend {
        plan: plan.clone(),
        backend: Arc::new(ProcessBackend::new(Supervisor::new(plan.clone()))),
    });
    if shared.plan != plan {
        return Err(failure(
            LibraryCallErrorKind::Unavailable,
            "helper_identity",
            "Native helper manifest differs from the accepted process supervisor",
        ));
    }
    Ok(shared.backend.clone())
}
impl Backend {
    pub fn new() -> Result<Self, LibraryCallError> {
        Self::new_with_provider(None)
    }
    pub fn new_with_provider(
        provider: Option<&crate::platform::NativeHelperProvider>,
    ) -> Result<Self, LibraryCallError> {
        // One process supervisor for this App process, including stopped/old Runs.
        // ReapOverdue quarantine therefore cannot be reset by creating another Run.
        let backend = backend_for(&BACKEND, provider)?;
        Ok(Self {
            backend,
            launch: None,
        })
    }
    pub fn set_launch(&mut self, launch: Launch) {
        self.launch = Some(launch);
    }
    pub fn call(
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
                .map_err(crate::functions::builtin::sdk_error)?;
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
                .map_err(crate::functions::builtin::sdk_error)?;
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
                .map_err(crate::functions::builtin::sdk_error)?;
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
    pub fn submit(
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
    pub fn submit_typed(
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
    pub fn submit_buffer(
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
pub static SCALAR_SLOTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(any(test, feature = "test-support"))]
pub fn scalar_retention_slots_for_test() -> usize {
    SCALAR_SLOTS.load(std::sync::atomic::Ordering::Acquire)
}
pub(crate) struct ScalarReservation;
impl ScalarReservation {
    pub fn reserve() -> Result<Self, LibraryCallError> {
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
pub(crate) struct Call {
    task: ProcessCall,
    digest: String,
}
impl Call {
    pub fn poll(&self) -> Option<Result<Receipt, LibraryCallError>> {
        self.task.try_recv().map(|r| {
            r.map_err(map_error).and_then(|output| {
                if let CheckedOutcome::Business(error) = output.outcome() {
                    return Err(crate::functions::builtin::sdk_error(error.clone()));
                }
                Ok(Receipt {
                    output,
                    digest: self.digest.clone(),
                })
            })
        })
    }
}
pub(crate) struct Receipt {
    output: ValidatedProcessOutput,
    digest: String,
}
impl Receipt {
    pub fn check(&self, binding: &CompiledLibraryCall) -> Result<(), LibraryCallError> {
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
        pub struct $task(Call);
        impl $task {
            pub fn set_completion_waker(&mut self, wake: Option<crate::platform::RuntimeWaker>) {
                self.0.task.set_completion_waker(wake);
            }
            pub fn poll(&mut self) -> Option<Result<$output, LibraryCallError>> {
                self.0.poll().map(|r| r.map($output))
            }
            pub fn cancel(&self) {
                self.0.task.cancel();
            }
            #[cfg(any(test, feature = "test-support"))]
            pub fn is_running(&self) -> bool {
                self.0.task.phase() != cell_blueprint_function_wasm::process::Phase::Deliverable
            }
            #[cfg(any(test, feature = "test-support"))]
            pub fn is_finished(&self) -> bool {
                self.0.task.phase() == cell_blueprint_function_wasm::process::Phase::Deliverable
            }
        }
        pub struct $output(Receipt);
    };
}
task!(Task, Output);
task!(TypedTask, TypedOutput);
task!(BufferTask, BufferOutput);
impl Output {
    pub fn values(&self, binding: &CompiledLibraryCall) -> Result<OwnedOutputs, LibraryCallError> {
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
    pub fn values<'a>(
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
    pub fn stage(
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
pub fn map_error(error: ProcessError) -> LibraryCallError {
    if let Some(node) = error.node_error() {
        return crate::functions::builtin::sdk_error(node.clone());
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

pub(crate) struct HostRequest(cell_blueprint_function_wasm::controlled_host::Request);
impl HostRequest {
    pub fn guest(
        &self,
    ) -> Result<cell_blueprint_function::host_task::GuestRequest, LibraryCallError> {
        self.0.guest().map_err(crate::functions::builtin::sdk_error)
    }
}
impl Task {
    pub fn host_request(&mut self) -> Result<Option<HostRequest>, LibraryCallError> {
        Ok(self.0.task.try_host_request().map(HostRequest))
    }
    pub fn reply_host(
        &mut self,
        request: HostRequest,
        accepted: bool,
    ) -> Result<(), LibraryCallError> {
        let response = request
            .0
            .response(accepted)
            .map_err(crate::functions::builtin::sdk_error)?;
        self.0
            .task
            .reply_host(request.0, response)
            .map_err(map_error)
    }
}

pub(crate) struct NumberRequest(cell_blueprint_function_wasm::controlled_number::Request);
impl NumberRequest {
    pub fn guest(
        &self,
    ) -> Result<cell_blueprint_function::public_number_host::GuestNumberRequest, LibraryCallError>
    {
        self.0.guest().map_err(crate::functions::builtin::sdk_error)
    }
}
impl Task {
    pub fn number_request(&mut self) -> Result<Option<NumberRequest>, LibraryCallError> {
        Ok(self.0.task.try_number_request().map(NumberRequest))
    }
    pub fn reply_number(
        &mut self,
        request: NumberRequest,
        status: u32,
        value: f64,
    ) -> Result<(), LibraryCallError> {
        let response = request
            .0
            .response(status, value)
            .map_err(crate::functions::builtin::sdk_error)?;
        self.0
            .task
            .reply_number(request.0, response)
            .map_err(map_error)
    }
}

pub(crate) struct AnimatorRequest(cell_blueprint_function_wasm::controlled_animator::Request);
impl AnimatorRequest {
    pub fn guest(
        &self,
    ) -> Result<cell_blueprint_function::animator_host::GuestAnimatorRequest, LibraryCallError>
    {
        self.0.guest().map_err(crate::functions::builtin::sdk_error)
    }
}
impl Task {
    pub fn animator_request(&mut self) -> Result<Option<AnimatorRequest>, LibraryCallError> {
        Ok(self.0.task.try_animator_request().map(AnimatorRequest))
    }
    pub fn reply_animator(
        &mut self,
        request: AnimatorRequest,
        status: u32,
        value: f64,
    ) -> Result<(), LibraryCallError> {
        let response = request
            .0
            .response(status, value)
            .map_err(crate::functions::builtin::sdk_error)?;
        self.0
            .task
            .reply_animator(request.0, response)
            .map_err(map_error)
    }
}

#[cfg(test)]
mod policy_admission_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn known_unexecuted_policy_failure_does_not_poison_or_replace_the_supervisor() {
        let cache = std::sync::OnceLock::new();
        assert!(drain_state_for(&cache).is_none());
        assert!(
            cache.get().is_none(),
            "observation cannot initialize a backend or ask a helper provider"
        );
        assert!(backend_for(&cache, None).is_err());
        assert!(cache.get().is_none());
        let directory = tempfile::tempdir().unwrap();
        let helper = directory.path().join("signed-helper");
        std::fs::write(&helper, b"verified test helper; never executed").unwrap();
        let digest: [u8; 32] = Sha256::digest(b"verified test helper; never executed").into();
        let provider: crate::platform::NativeHelperProvider = Arc::new(move || {
            HelperPlan::new(helper.clone(), digest, Vec::new()).map_err(map_error)
        });
        let first = backend_for(&cache, Some(&provider)).unwrap();
        assert!(cache.get().is_some());
        assert!(drain_state_for(&cache).unwrap().is_settled());
        assert!(backend_for(&cache, None).is_err());
        let different_helper = directory.path().join("different-trusted-helper");
        std::fs::write(&different_helper, b"verified test helper; never executed").unwrap();
        let different: crate::platform::NativeHelperProvider = Arc::new(move || {
            HelperPlan::new(different_helper.clone(), digest, Vec::new()).map_err(map_error)
        });
        assert!(
            backend_for(&cache, Some(&different)).is_err(),
            "a different valid local policy cannot silently borrow the first backend"
        );
        let second = backend_for(&cache, Some(&provider)).unwrap();
        assert!(
            Arc::ptr_eq(&first, &second),
            "a new Run cannot reset an accepted supervisor or its quarantine"
        );
        assert_eq!(first.drain_state(), second.drain_state());
    }
}
