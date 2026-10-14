use super::*;
use cell_blueprint_function_wasm::{
    ValidatedModule,
    native::{NativeBackend, NativeError, NativeErrorKind, NativeOutput, NativeTask},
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
}
pub(super) struct Task(NativeTask);
impl Task {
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
