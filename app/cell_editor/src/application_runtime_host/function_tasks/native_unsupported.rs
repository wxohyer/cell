//! Unsupported Native OS explicitly refuses external tasks; never falls back.
use super::*;
use cell_blueprint_function_wasm::ValidatedModule;
fn unsupported() -> LibraryCallError {
    failure(
        LibraryCallErrorKind::Unavailable,
        "native_process_unsupported",
        "Native external Task helper is supported only on Unix",
    )
}
pub(super) struct Backend;
impl Backend {
    pub(super) fn new() -> Result<Self, LibraryCallError> {
        Err(unsupported())
    }
    pub(super) fn submit(
        &mut self,
        _: Arc<ValidatedModule>,
        _: u32,
        _: &str,
        _: Vec<u8>,
    ) -> Result<Task, LibraryCallError> {
        Err(unsupported())
    }
    pub(super) fn submit_typed(
        &mut self,
        _: Arc<ValidatedModule>,
        _: u32,
        _: &str,
        _: Vec<u8>,
        _: Box<dyn Send>,
    ) -> Result<TypedTask, LibraryCallError> {
        Err(unsupported())
    }
    pub(super) fn submit_buffer(
        &mut self,
        _: Arc<ValidatedModule>,
        _: u32,
        _: &str,
        _: cell_blueprint_function::buffer::HostCall,
        _: Box<dyn Send>,
        _: Box<dyn Send>,
        _: usize,
    ) -> Result<BufferTask, LibraryCallError> {
        Err(unsupported())
    }
}
macro_rules! task {
    ($task:ident, $output:ident) => {
        pub(super) struct $task;
        pub(super) struct $output;
        impl $task {
            pub(super) fn set_completion_waker(&mut self, _: Option<eui_winit::HostWaker>) {}
            pub(super) fn poll(&mut self) -> Option<Result<$output, LibraryCallError>> {
                Some(Err(unsupported()))
            }
            pub(super) fn cancel(&self) {}
            #[cfg(test)]
            pub(super) fn is_running(&self) -> bool {
                false
            }
            #[cfg(test)]
            pub(super) fn is_finished(&self) -> bool {
                true
            }
        }
    };
}
task!(Task, Output);
task!(TypedTask, TypedOutput);
task!(BufferTask, BufferOutput);
impl Output {
    pub(super) fn values(&self, _: &CompiledLibraryCall) -> Result<OwnedOutputs, LibraryCallError> {
        Err(unsupported())
    }
}
impl TypedOutput {
    pub(super) fn values(
        &self,
        _: &CompiledLibraryCall,
    ) -> Result<&BTreeMap<String, cell_blueprint_function::typed::DataValue>, LibraryCallError>
    {
        Err(unsupported())
    }
}
impl BufferOutput {
    pub(super) fn stage(
        &mut self,
        _: &CompiledLibraryCall,
        _: &mut RunSession,
        _: &mut cell_runtime::LibraryTaskBytesPermit,
    ) -> Result<NamedValues, LibraryCallError> {
        Err(unsupported())
    }
}

pub(super) struct HostRequest;
impl HostRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::host_task::GuestRequest, LibraryCallError> {
        Err(unsupported())
    }
}
impl Task {
    pub(super) fn host_request(&mut self) -> Result<Option<HostRequest>, LibraryCallError> {
        Ok(None)
    }
    pub(super) fn reply_host(&mut self, _: HostRequest, _: bool) -> Result<(), LibraryCallError> {
        Err(unsupported())
    }
}

pub(super) struct NumberRequest;
impl NumberRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::public_number_host::GuestNumberRequest, LibraryCallError>
    {
        Err(unsupported())
    }
}
impl Task {
    pub(super) fn number_request(&mut self) -> Result<Option<NumberRequest>, LibraryCallError> {
        Ok(None)
    }
    pub(super) fn reply_number(
        &mut self,
        _: NumberRequest,
        _: u32,
        _: f64,
    ) -> Result<(), LibraryCallError> {
        Err(unsupported())
    }
}

pub(super) struct AnimatorRequest;
impl AnimatorRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::animator_host::GuestAnimatorRequest, LibraryCallError>
    {
        Err(unsupported())
    }
}
impl Task {
    pub(super) fn animator_request(&mut self) -> Result<Option<AnimatorRequest>, LibraryCallError> {
        Ok(None)
    }
    pub(super) fn reply_animator(
        &mut self,
        _: AnimatorRequest,
        _: u32,
        _: f64,
    ) -> Result<(), LibraryCallError> {
        Err(unsupported())
    }
}
