//! Unsupported Native OS explicitly refuses external tasks; never falls back.
use super::*;
use cell_blueprint_function_wasm::ValidatedModule;
pub fn unsupported() -> LibraryCallError {
    failure(
        LibraryCallErrorKind::Unavailable,
        "native_process_unsupported",
        "Native external Task helper is supported only on Unix",
    )
}
pub(crate) struct Backend;
impl Backend {
    pub fn new() -> Result<Self, LibraryCallError> {
        Err(unsupported())
    }
    pub fn submit(
        &mut self,
        _: Arc<ValidatedModule>,
        _: u32,
        _: &str,
        _: Vec<u8>,
    ) -> Result<Task, LibraryCallError> {
        Err(unsupported())
    }
    pub fn submit_typed(
        &mut self,
        _: Arc<ValidatedModule>,
        _: u32,
        _: &str,
        _: Vec<u8>,
        _: Box<dyn Send>,
    ) -> Result<TypedTask, LibraryCallError> {
        Err(unsupported())
    }
    pub fn submit_buffer(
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
        pub struct $task;
        pub struct $output;
        impl $task {
            pub fn set_completion_waker(&mut self, _: Option<crate::platform::RuntimeWaker>) {}
            pub fn poll(&mut self) -> Option<Result<$output, LibraryCallError>> {
                Some(Err(unsupported()))
            }
            pub fn cancel(&self) {}
            #[cfg(any(test, feature = "test-support"))]
            pub fn is_running(&self) -> bool {
                false
            }
            #[cfg(any(test, feature = "test-support"))]
            pub fn is_finished(&self) -> bool {
                true
            }
        }
    };
}
task!(Task, Output);
task!(TypedTask, TypedOutput);
task!(BufferTask, BufferOutput);
impl Output {
    pub fn values(&self, _: &CompiledLibraryCall) -> Result<OwnedOutputs, LibraryCallError> {
        Err(unsupported())
    }
}
impl TypedOutput {
    pub fn values(
        &self,
        _: &CompiledLibraryCall,
    ) -> Result<&BTreeMap<String, cell_blueprint_function::typed::DataValue>, LibraryCallError>
    {
        Err(unsupported())
    }
}
impl BufferOutput {
    pub fn stage(
        &mut self,
        _: &CompiledLibraryCall,
        _: &mut RunSession,
        _: &mut cell_runtime::LibraryTaskBytesPermit,
    ) -> Result<NamedValues, LibraryCallError> {
        Err(unsupported())
    }
}

pub(crate) struct HostRequest;
impl HostRequest {
    pub fn guest(
        &self,
    ) -> Result<cell_blueprint_function::host_task::GuestRequest, LibraryCallError> {
        Err(unsupported())
    }
}
impl Task {
    pub fn host_request(&mut self) -> Result<Option<HostRequest>, LibraryCallError> {
        Ok(None)
    }
    pub fn reply_host(&mut self, _: HostRequest, _: bool) -> Result<(), LibraryCallError> {
        Err(unsupported())
    }
}

pub(crate) struct NumberRequest;
impl NumberRequest {
    pub fn guest(
        &self,
    ) -> Result<cell_blueprint_function::public_number_host::GuestNumberRequest, LibraryCallError>
    {
        Err(unsupported())
    }
}
impl Task {
    pub fn number_request(&mut self) -> Result<Option<NumberRequest>, LibraryCallError> {
        Ok(None)
    }
    pub fn reply_number(
        &mut self,
        _: NumberRequest,
        _: u32,
        _: f64,
    ) -> Result<(), LibraryCallError> {
        Err(unsupported())
    }
}

pub(crate) struct AnimatorRequest;
impl AnimatorRequest {
    pub fn guest(
        &self,
    ) -> Result<cell_blueprint_function::animator_host::GuestAnimatorRequest, LibraryCallError>
    {
        Err(unsupported())
    }
}
impl Task {
    pub fn animator_request(&mut self) -> Result<Option<AnimatorRequest>, LibraryCallError> {
        Ok(None)
    }
    pub fn reply_animator(
        &mut self,
        _: AnimatorRequest,
        _: u32,
        _: f64,
    ) -> Result<(), LibraryCallError> {
        Err(unsupported())
    }
}
