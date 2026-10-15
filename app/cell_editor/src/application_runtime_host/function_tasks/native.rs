use super::*;
use cell_blueprint_function_wasm::{
    ValidatedModule,
    native::{
        NativeBackend, NativeBufferOutput, NativeBufferTask, NativeError, NativeErrorKind,
        NativeOutput, NativeTask, NativeTypedOutput, NativeTypedTask,
    },
};
pub(super) struct Backend(NativeBackend);
impl Backend {
    pub(super) fn new() -> Result<Self, LibraryCallError> {
        NativeBackend::new().map(Self).map_err(map_error)
    }
    pub(super) fn submit(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        _function: &str,
        request: Vec<u8>,
    ) -> Result<Task, LibraryCallError> {
        self.0
            .submit(module, entry, request)
            .map(Task)
            .map_err(map_error)
    }
    pub(super) fn submit_typed(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        _function: &str,
        request: Vec<u8>,
        lease: Box<dyn Send>,
    ) -> Result<TypedTask, LibraryCallError> {
        self.0
            .submit_typed_leased(module, entry, request, lease)
            .map(TypedTask)
            .map_err(map_error)
    }
    pub(super) fn submit_buffer(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        _function: &str,
        host: cell_blueprint_function::buffer::HostCall,
        execution_lease: Box<dyn Send>,
        output_lease: Box<dyn Send>,
        _output_capacity: usize,
    ) -> Result<BufferTask, LibraryCallError> {
        self.0
            .submit_buffer(module, entry, host, execution_lease, output_lease)
            .map(BufferTask)
            .map_err(map_error)
    }
}
pub(super) struct Task(NativeTask);
impl Task {
    #[cfg(test)]
    pub(super) fn is_finished(&self) -> bool {
        self.0.is_finished()
    }
    pub(super) fn set_completion_waker(&mut self, wake: Option<eui_winit::HostWaker>) {
        self.0.set_completion_waker(wake);
    }

    pub(super) fn poll(&mut self) -> Option<Result<Output, LibraryCallError>> {
        self.0
            .try_recv()
            .map(|result| result.map(Output).map_err(map_error))
    }
    pub(super) fn cancel(&self) {
        self.0.cancel();
    }
}
pub(super) struct Output(NativeOutput);
impl Output {
    pub(super) fn values(
        &self,
        binding: &CompiledLibraryCall,
    ) -> Result<OwnedOutputs, LibraryCallError> {
        if let ImplementationRef::Wasm { module_digest, .. } = &binding.reference().implementation
            && module_digest == &self.0.module_digest
        {
            return Ok(self.0.outputs.clone());
        }
        Err(failure(
            LibraryCallErrorKind::Protocol,
            "identity_mismatch",
            "native output belongs to a different frozen module",
        ))
    }
}
fn map_error(error: NativeError) -> LibraryCallError {
    if let Some(node) = error.node_error {
        return crate::builtin_function_libraries::sdk_error(node);
    }
    let (kind, code) = match error.kind {
        NativeErrorKind::Cancelled => (LibraryCallErrorKind::Cancelled, "cancelled"),
        NativeErrorKind::Deadline | NativeErrorKind::PreparationDeadline => {
            (LibraryCallErrorKind::Timeout, "timeout")
        }
        NativeErrorKind::Trap => (LibraryCallErrorKind::Trap, "trap"),
        NativeErrorKind::Fuel | NativeErrorKind::Budget | NativeErrorKind::QueueFull => {
            (LibraryCallErrorKind::Budget, "budget")
        }
        NativeErrorKind::Closed => (LibraryCallErrorKind::Unavailable, "unavailable"),
        _ => (LibraryCallErrorKind::Protocol, "protocol"),
    };
    failure(kind, code, error.message)
}

pub(super) struct TypedTask(NativeTypedTask);
impl TypedTask {
    pub(super) fn set_completion_waker(&mut self, wake: Option<eui_winit::HostWaker>) {
        self.0.set_completion_waker(wake);
    }

    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        self.0.is_running()
    }
    pub(super) fn poll(&mut self) -> Option<Result<TypedOutput, LibraryCallError>> {
        self.0
            .try_recv()
            .map(|r| r.map(TypedOutput).map_err(map_error))
    }
    pub(super) fn cancel(&self) {
        self.0.cancel();
    }
}
pub(super) struct TypedOutput(NativeTypedOutput);
impl TypedOutput {
    pub(super) fn values<'a>(
        &'a self,
        binding: &CompiledLibraryCall,
    ) -> Result<
        &'a std::collections::BTreeMap<String, cell_blueprint_function::typed::DataValue>,
        LibraryCallError,
    > {
        if !matches!(&binding.reference().implementation,ImplementationRef::Wasm {module_digest,..} if module_digest==self.0.module_digest())
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "identity_mismatch",
                "typed result differs from frozen module",
            ));
        }
        Ok(self.0.outputs().values())
    }
}
pub(super) struct BufferTask(NativeBufferTask);
impl BufferTask {
    pub(super) fn set_completion_waker(&mut self, wake: Option<eui_winit::HostWaker>) {
        self.0.set_completion_waker(wake);
    }

    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        self.0.is_running()
    }
    pub(super) fn poll(&mut self) -> Option<Result<BufferOutput, LibraryCallError>> {
        self.0
            .try_recv()
            .map(|result| result.map(BufferOutput).map_err(map_error))
    }
    pub(super) fn cancel(&self) {
        self.0.cancel();
    }
}
pub(super) struct BufferOutput(NativeBufferOutput);
impl BufferOutput {
    pub(super) fn stage(
        &mut self,
        binding: &CompiledLibraryCall,
        session: &mut RunSession,
        permit: &mut cell_runtime::LibraryTaskBytesPermit,
    ) -> Result<NamedValues, LibraryCallError> {
        if !matches!(&binding.reference().implementation, ImplementationRef::Wasm { module_digest, .. } if module_digest == &self.0.module_digest)
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "identity_mismatch",
                "buffer result differs from frozen module",
            ));
        }
        let output = self.0.outputs();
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
                "buffer output tuple differs from frozen ports",
            ));
        }
        let mut scalars = NamedValues::new();
        for (id, port) in binding.outputs() {
            if port.value_type == cell_blueprint_function::ScalarType::Bytes {
                let bytes = output.buffers.get(&port.key).ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Output,
                        "output",
                        "missing Bytes member",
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
                let scalar = output.scalars.get(&port.key).ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Output,
                        "output",
                        "missing scalar member",
                    )
                })?;
                scalars.insert(*id, value_from_scalar(scalar.clone()));
            }
        }
        Ok(scalars)
    }
}
