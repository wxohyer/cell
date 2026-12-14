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
        }
    };
}
task!(Task, Output);
task!(TypedTask, TypedOutput);
task!(BufferTask, BufferOutput);
#[cfg(any(test, feature = "test-support"))]
impl Task {
    pub fn is_finished(&self) -> bool {
        true
    }
}
#[cfg(test)]
impl TypedTask {
    pub fn is_running(&self) -> bool {
        false
    }
}
#[cfg(test)]
impl BufferTask {
    pub fn is_running(&self) -> bool {
        false
    }
}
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

pub(super) enum ObjectTask {}
impl Backend {
    pub(super) fn submit_object(
        &mut self,
        _: Arc<ValidatedModule>,
        _: u32,
        _: Vec<u8>,
    ) -> Result<ObjectTask, LibraryCallError> {
        Err(unsupported())
    }
}
impl ObjectTask {
    pub(super) fn poll(
        &mut self,
    ) -> Option<Result<cell_blueprint_function::node_v2::NodeCallOutcome, LibraryCallError>> {
        match *self {}
    }
    pub(super) fn set_completion_waker(&mut self, _: Option<crate::platform::RuntimeWaker>) {
        match *self {}
    }
    pub(super) fn cancel(&self) {
        match *self {}
    }
}
